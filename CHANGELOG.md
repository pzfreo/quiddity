# Changelog

All notable changes to quiddity-rust and haecceity. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Alpha 1's gates and their evidence are
in [docs/alpha1.md](docs/alpha1.md).

## Unreleased

- **haecceity: a turned face could be read as the other part of its surface (For #983).** Where a turned profile runs from its axis back to it, as in a cone with a rounded tip whose arc isn't centred exactly, a face on one part of it could be read as the other part. `Classifier::classify` then called points inside the solid `Out`, and `FaceProbe::distance`, `Part::bounds`, `solid_bounds` and `face_bounds` were wrong with it, without a warning.
  - **Now** such a face is read from its seam, the edge it uses twice: the face lies on both sides of it. A small hole, flat or peg on the axis stays open: what counts as a point on the axis is measured by how exactly the file's edges lie on the surface, not by a fixed length. One smaller than that is read as before.
  - **What you may notice:** boxes, distances and inside or outside of such parts are right where they were wrong. A stretched ball among our test files had a box 0.12 mm high and has 4.03 now.
  - **How much:** 12,533 made-up turned faces were compared with closed forms: full turns, tips, lobes, and holes, pegs and flats beside the axis from ordinary to a thousandth of a millimetre. 6,699 were right before and all still are. Of the 5,834 wrong ones 5,172 are right now.
  - **Not cured:** the other 662 are read as before. In most of them nothing in the file tells which part is meant, or no edge reaches the narrow place the question is about, such as 61 tips on a full circle that is turned through its own axis.
  - **Not covered:** faces without a seam, such as half a turn, are read as before and can still be wrong (#992, #956). So is `Part::domain`, and with it the outline of such a face in drawings.
  - **Turned faces that are drilled across can still be read wrong:** 22 of 720 files made with Open CASCADE, all with a hole drilled beside the axis. They were wrong before too.
  - **Single points beside the axis:** within a few hundredths of a millimetre of a narrow neck or a small rim they can still come out wrong or `Unknown`.
  - **Worse than before, in hand-made files only:** a face that goes all the way round without a seam, cut by an edge that ends free within 0.002 mm of a narrow place on its axis, can lose the part beyond it, where it was right before (217 files, necks up to 0.03 mm). We know of no program that writes this.
  - **A face of two lobes whose seam is cut short at a narrow neck,** up to about 0.002 mm plus a thousandth of the part's size, is held only as far as the seam goes. Before, such a face held nothing or, with a rim, sometimes all of itself: with a rim it can be wrong now where it was right. In files with few decimals it can't be told from a face of one lobe.
  - **Volumes and areas** are worked out as before. But in files with senses written the wrong way round, five had a wrong volume, by 5 to 49%, and get none now, because the check of senses at import no longer turns faces on a wrong reading. Three of them lose a face's area that was right, as do two rounded copies.
  - **Time:** files with many such faces take up to 20% longer to read and ask (60 files with small rims), 7% over 102 ordinary turned faces. Parts without such a face take as long as before.

- **haecceity: a mesh is closed in more cases (For #983).** Where a triangle came out facing against the surface, `Part::mesh` left it out, and that left a hole with three open sides, even with every face meshed. It happened round the pole of a ball or cone written as a spline, and with long thin triangles in flat and spline faces.
  - **Now** such a triangle inside a face shares its corners out with its neighbour instead. Only where both new triangles face the surface's way, keep to the chordal deflection asked for, and lie on no side that is there already.
  - **How much:** of our 1,780 readable test files, meshed to a thousandth of the part's diagonal, 51 had a hole from such a triangle, now 36. Three times finer it is 44 and 36, ten times coarser 52 and 40, fifty times coarser 52 and 32. At none of the four has a file more open sides or more refused faces than before. All other meshes are the same to the last bit.
  - **A mesh can still have a hole.** Not cured are such triangles on a face's boundary, groups of them where the neighbour is folded as well, and those where the swap would fold again or leave the deflection. To know, pass the whole result of `Part::mesh` to `mesh::open_edges`: the mesh is closed if every face is meshed and the counts are all zero. `FaceMesh::folded_dropped` counts the triangles left out. Both are in the documentation of `Part::mesh` now.
  - A face that was refused because too much of it came out folded is given now only if it is closed, and refused as before if folds are left.

- **haecceity: numbers of absurd size in a STEP file no longer stop the program.** With a coordinate such as `1.E200` in a spline edge, `Part::bounds`, `face_bounds` and recognition panicked, and the whole program with them, the `quiddity` command too. Other such files gave a box out to 1e308 mm, without a warning.
  - **Now:** a coordinate, radius, other length of a conic or offset beyond 1e30 mm can't be used (the observable universe is 9e29 mm across). It is counted in mm, so 1E30 is beyond it in a file in inches or metres. Nor can a spline weight above 1e30 or below 1e-30.
  - **What you get:** the edge or face with such a number is unresolved, as with other geometry that can't be read: `unresolved_edges()` and `unresolved_faces()` list it, `quiddity FILE` prints a warning, and the rest of the part keeps its box. Where nothing can stand in, at a vertex or on a closed edge, the file is refused with an error that names the edge (for a ball's own vertex, the face).
  - A number such as `1.E400`, which no program can hold, is refused with its line and column, as before.
  - `Part::transformed` and the placed readers refuse a move by more than 1e30 mm.
  - **A line trimmed out to such a number is read as the line itself,** as a whole edge or as the line a surface is swept from. Some systems write a `TRIMMED_CURVE` from 0 to 1E30 or 2E100 for a line without an end; the edge's vertices and the face's edges say where it ends. This starts at 5e29 mm. Where such a trim ran to both sides or lay under a surface, the part often had no mass before, or a face without a mesh; now it is read as with a plain line.
  - Nothing else changes for files without such numbers.
  - **Not covered:** wrong numbers of a size that can be calculated with, such as 1e15 mm, are taken as they stand. Such a file can take minutes. And a composite curve with such a far trimmed line in it is unresolved now, with a warning; some of these were read before.

- **A recess whose wall a round hole cuts is read as one without the hole (For #714).** The hole leaves two strips of the wall, and each was read as a wall of its own. So there were slices instead of the recess, two channels for one slot for example, or nothing at all.
  - **Now:** the strips count as one wall if the hole is all that parts them: both end on the same round cut, the wall opposite covers the gap and the hole doesn't reach it, and nothing stands in between. If one of a wall's gaps can't be closed so, none is. Two pockets with material left between them stay two, and so do two keyways of one bore.
  - **Which recesses:** slots, pockets, channels, blind slots open at one edge (if they run in from it further than they are deep), four-walled and other rings of walls, and openings right through the part (`section_passages`). The floor may have a round. A counterbored or countersunk hole counts as one hole. It also holds for several holes in a wall, holes in both walls at different places, a hole drawn as two half cylinders, and a round bulge that isn't a through-hole.
  - **What is given is whole:** such a recess is as long as both of its walls and open where it says so, and a ring of walls has whole walls and reaches a flat floor. A pocket with a chamfer along its floor is a ring that ends at the chamfer, so with a hole in its wall it isn't read.
  - **If the hole takes most of the floor,** the pocket is still a pocket where some of the floor is left beside the hole.
  - **What moves:** `faces` lists all strips of a wall, and later numbers in `pockets`, `slots`, `channels` and `section_recesses` move where records go or come. In our 947 test files three parts change: two lose false pockets, and one of them gets the right channel instead; in the third a slot names its side walls too, and its `deferred:slots:` name in the plan with them. No planned dimension changes.
  - **A reason code was added:** `recess.pocket_superseded_by_cut_pocket` (`ReasonCode::PocketSupersededByCutPocket`), last in `ReasonCode::ALL`. It says that a slice beside a cut gave way to the whole pocket.
  - **Without a hole, too:** a pocket a few mm long whose walls are drawn in several pieces could be given as a ring of walls only (`prismatic_pockets`), because its ends were compared after rounding to 0.01 mm. It is in `pockets` now, like the same pocket with undivided walls.
  - **Not covered:** cuts with flat sides, cuts that are only conical, holes across the wall, two holes that overlap, and a hole that reaches the recess's corner, such as a corner relief, or cuts two opposite walls at one place; a corner notch whose wall the hole cuts; a pocket with a chamfered floor; and a pocket with a round floor whose hole also takes from the round of a second wall near a corner. Those two aren't read. Nor is a blind slot that is deeper than it runs in from the edge: a wrong corner pocket can stay there, as before. Parts turned out of the axes in a file with 7 decimals or fewer are often not read.
- **haecceity writes PMI to a STEP file about four to six times faster (#1019).** The schema check after the write asked the same things of every record. It now works them out once for each entity type, and looks for the file's own rule violations only when the result has one. Files and reports are unchanged.

- **The name of a step's wall no longer depends on the last digits of a size (For #714).** In the dimension plan the place of a wall is matched to its plane. The place was rounded to 0.001 mm first, and if that moved it by more than 0.0001 mm the plane was missed. The wall then took in the faces beside it, as the end of a ramp does. So the same wall could be named by one face in one revision and by three in the next.
  - **What you must do:** if you name step walls by the faces in the plan's input (`steps.shoulders`, `support.faces`), such names can change once. Of our 947 test files five have one that does, of the 882 fixtures one. Against 0.7.7 it is the same six. No dimension and no requirement's id changes there. Other parts can have more of them: of plain walls in made-up parts about three in four were affected. In rare cases a wall that was measured twice, once by its rounded place, is measured once.
  - **Still wrong, as before:** the name of a step that runs right through the part still depends on its size. At most sizes its height is `step:8`, for example, and where the size is round `plane:8`.

- **haecceity: PMI text with Western European letters can be written.** A note with `ä`, `ö`, `ü`, `ß` or any other accented letter but é, è, á, à and their capitals refused the whole write, as an internal error. Now all letters of Latin-1 are drawn, `À` to `ÿ`, such as in German, French, Spanish, Portuguese and the Nordic languages, and the sign `÷`.
  - **The text is stored as typed.** No letter is replaced or spelled out. `Ø` and `ø` are still drawn as the diameter sign.
  - **What you see differently:** the accents over small é, è, á and à sit lower, and those over É and È a hair further right. In a notes block the line with such a small letter is no longer stretched by its accent, so it and the lines below move up, in our one example by a third of the letter height. A note on a feature with one of the new letters gets its callout; before it was written without one, with a warning.
  - **Still not drawn:** letters beyond Latin-1, such as `Œ`, `ő` or Chinese, signs such as `€`, `«` or `–`, and accented letters stored as two characters. In a part's notes and in labels this is `WriteError::Refused` now, which names the item, the letter and the text, for all parts at once. `brep_write::write_step` leaves out only that item and what refers to it, with the reason in its report; before, it wrote no PMI at all. A note on a feature is still written without its callout, with a warning.

- **haecceity: `common_volume` gives 0 for solids that touch where rounds run out (For #954).** Where a round wall runs out beside a flat one, such as a tube cut to fit a bar with rounded edges, no proof was found that the two share nothing, and there was no answer. Now such places are looked at point by point.
  - **How exact:** as before, such a 0 can hide a layer of at most 2e-6 mm. Beside rounds that run out it can hide as much again as beside edges: 1e-8 of the smaller solid, and never more than 1e-3 mm³.
  - **Cost:** on the 947 test files unchanged. A question that still has no answer after this can take several times as long as before: at worst 8 times in our tests, and the longest took 101 billion instructions instead of 52, about 6 seconds. Where a point was found that lies in both solids, nothing is added.
  - **Nothing is lost:** the new look comes only after the old one, and only where that found no proof.
  - **Not covered:** mitred joints whose rounds run into each other at a corner.

## 0.7.8-rc.1 (2027-01-01)

**A release candidate, for users of 0.7.7 to try.** More notches, steps and touching parts are read right, and several wrong answers are gone that came without a warning. What is still wrong is listed below; the worst of it is not new.

- **What you must do.** Nothing for most. Manifests written by 0.7.7 must be made again, as after every release. Make saved results again for parts where one flat STEP face holds several separate areas, or where a step's wall is divided into faces.
- **If a Python program of yours turns warnings into errors:** it now also stops at a part where one flat face holds several separate areas, or where a flat face's outlines cross or touch.
- **What you gain.**
  - A part where one flat STEP face holds several separate areas is read as if they were separate faces. Before, one such face could cost it all its features.
  - Short square notches cut in from an edge are found, and steps and ramps whose wall is divided into faces. Such a ramp has its two dimensions again.
  - Depths of holes and counterbores are given unrounded too, in the new key `exact_depth`.
  - Balls without a full seam, such as a bead with a bore or a ball with a flat, are read on the right side: points, shared volumes, boxes and drawings. Points beside the tip of a cone or the pole of a ball are, too.
  - More pairs of solids that only touch get their shared volume of 0, such as a nut on a rod, and more with round walls that dip into flat ones get a volume.
  - `Part::bounds` no longer stops the program on threads with very short spline edges.
  - New in Rust, only on request: features from a triangle mesh.
- **What reads differently.**
  - **Two openings in line with a floor or skin between them** are two slots now, where the floor is thicker than 0.001 mm. Up to 1% of material used to count as nothing, so there can be two short slots for one long one.
  - **A short notch** is in `edge_open_prismatic_recesses` and `section_recesses`, and some of the `step_levels` it gave before are gone.
  - **Sizes from a mesh are estimates:** status `estimated_from_mesh`, never `verified`.
  - Later numbers of `risers`, and the names in the dimension plan that list a wall's faces, can move for a part with a divided wall.
- **What is still wrong, without a warning.** All of it is so in 0.7.7 too.
  - **Thin closed outlines:** if a file writes the edge of a thin blade or foil as one closed spline and cuts it into several edges, a volume can come out up to three times too large, with the solid called valid. It begins where the two sides are nearer together than about 1/300 of the outline's length, at a sharp end already at 1/30. No edge in our 6,322 readable test files is affected (For #858).
  - **Turned parts that come to a point on their axis,** written as splines, such as rounded tips and lenses: points inside can read as outside, and boxes and distances can be wrong (#983, #956).
  - **A pocket or slot with a hole that cuts into its wall** can be missing, or be given as two thin false ones (#714). So can one whose corner a hole takes away.
  - **Spline faces that close on themselves:** a hole in one can count as material, and a piece of a ring can get an area several times too large (#858).
  - **Meshes:** about 1 part in 40 gets a small hole in its mesh, even with every face meshed. Ask `mesh::open_edges` over the whole part.
  - **A hole that just touches a wall:** if the file writes the flat faces beside it as one face, the part can have no features. Here a warning names the face, but its reason is wrong (#986).
- **What is still missing.** Many solids that touch at rounded edges or at cones, balls and tori still get no shared volume. No answer means not known, never zero.
- **Compared with 0.7.7** on 7,216 test files: 85 read differently, all made-up parts and each for a reason listed below. Nothing 0.7.7 had right was lost there, apart from the `step_levels` of short notches named above.
- **Time.** As 0.7.7 on five large parts: reading, recognition, face measurements, datums and plan together take between 0.1% fewer and 0.3% more instructions. A small part can take longer: a stepped shaft takes 8.6 billion instead of 5.0, about 0.4 seconds more, because a volume that can't be measured is tried a second way.

- **One flat STEP face that bounds separate regions is recognised as those regions (For #986).** STEP asks that a face be connected, but some systems write faces that share a plane as one, such as the rim of an open box and the rim of a post standing in it. One such face made the whole solid count as faulty: features were lost, or found but `unproved`, also far away from it.
  - **Now:** recognition, evidence, fingerprints and the dimension plan work on a copy of the part in which each region is a face of its own. An open box with a drilled post gets its hole, pocket and step levels, as it does when the two rims are two faces.
  - **Face numbers are the file's.** Every region is given under the number of the one face it is in, each number once in a list. So two features can name the same face, and in `face_accounting` a face counts as claimed if one of its regions is. A warning names each face that was split.
  - **PMI on such a face counts for none of its holes.** The file doesn't say which region a datum or dimension means, so a blind hole whose floor is one of the regions isn't taken as located by it.
  - **Datum candidates:** such a face is a `recess` only if all of its regions are, and it has the area of its regions together. With the regions side by side it was left out before.
  - **Comparing revisions:** features are matched by region. The fingerprints of such a part have one key more, `regions`, so that saved ones give the same answer as the STEP file; all other files have none. Quiddity 0.7.7 reads such a file and ignores the key. Two flat features in one face can have the same `FeatureFingerprint::face_key()`.
  - **Warnings:** the command line tells of each split face, also in `quiddity evidence`. In Python `recognise`, `recognise_with_evidence`, `evidence`, `fingerprints` and `correspond` raise a `UserWarning` for it, and for each face that couldn't be split. A program that turns warnings into errors stops there.
  - **When the loops leave it open,** the face stays whole and a warning names it: a loop doesn't close, crosses itself, runs the wrong way for its region, or comes within 0.000001 mm of another. This warning is new also for a face with just one region whose hole touches or crosses its rim.
  - **Counts can be smaller than for separate faces.** Where two regions of one face would give the same entry twice, such as in a thin wall's `rim_regions`, it is given once. Pairs in `face_pairs` are the same if their faces are and their thicknesses agree as recognition compares wall thicknesses (0.03%); the least of them is given.
  - **If you saved results for such a part,** make them again: it can have more features and dimensions, and records that are now `verified`.
  - The part as read, its measurements, `write_step` and PMI are unchanged. So `solid_is_geometrically_valid` still says no for such a part.
  - **Not covered:** curved faces; and separate regions bounded by curves other than lines and circles that lie within 0.0004 mm of each other, which stay whole. The Rust functions `risers_with_faces` and `recognise_risers` read the part as it is and don't split.

- **A step or ramp whose wall is divided into faces is one riser (For #714).** Some CAD systems write one flat wall as several faces. Divided side by side, a step's wall gave no riser at all; divided one above the other, one for each piece.
  - **Dimension plan:** a ramp divided one above the other lost both of its dimensions along its run without a warning, and one divided side by side got one to the dividing line. Now it is planned like an undivided one.
  - **Now:** faces in one plane that share an edge are read together, from the box around them. If their outline is no rectangle and one of them is a riser by itself, they are still read one by one, such as where a pocket's wall goes on in the step's wall.
  - **What moves:** `risers/N` and the `shoulder:` names in the plan, which list the faces. If you saved results of a part with a divided wall, its riser will correspond as `adapted`, or as new where it wasn't read before. In our 947 test files only one, made for divided walls, changes: 12 risers become 8.
  - **Not covered:** a wall that a hole or groove cuts into strips that don't touch; and parts that stand askew in a file with 5 decimals or fewer. There the faces of a wall no longer lie in one plane closely enough, and with 6 decimals that can happen too. They are read as before.

- **A step's position in the dimension plan is exact (For #714).** It was rounded to 0.001 mm where a step is located by its wall, so a planned dimension could be off by up to 0.0001 mm. Three of the 13,633 in our 947 test files move.

- **A square notch cut in from an edge is found also if it is shorter than wide (For #970).** Cut down from a face and open to one side, along the part's main directions, it was a slot only if it was at least as long as it is wide, one way or the other. A shorter one mostly gave step levels and no cut, so a drawing couldn't size or place it.
  - **Also found now:** such a notch of any length that opens in a face lying further in than the part's outermost one, such as in the floor of a step. The blind slot rule only takes one in the outermost face.
  - **What you get:** one record in `edge_open_prismatic_recesses`, and one in `section_recesses`. Such a notch is open on two sides. Where it can be read from both it is given with the smaller depth. Where the two depths are within 0.005 mm of each other, it is given as open in the larger face. A notch that was a `rectangular_blind_slots` or `pockets` record before still is, and nothing is added.
  - **Dimension plan:** the same dimensions as before, under the same names. The notch's own depth, width and length aren't planned yet; it is listed as deferred, as slots are.
  - **Step levels:** one or more of the notch's `step_levels` are no longer published. Its floor stays one. So does a wall that lies across the part's own main direction, because levels along that direction always stay. In a 60 x 40 x 20 block with the notch in its long side, both side walls stay and the back wall goes.
  - **Not covered:** a notch with a hole, a chamfer or a rounding on its floor, walls or edges; one that lies askew to the part; one whose shallower open side leans, even a little, such as in a sloped top or a drafted side; leaning grooves; and a notch through a ring's wall (#1002). In a file with few decimals a notch can still be missed.

- **Hole patterns and sets of equal holes no longer depend on which hole comes first in the file (For #858).** Two cases, both only where values lie at the edge of a tolerance: rows of holes whose openings lie some 0.0001 mm apart were one pattern or two, and holes whose diameters differ by some 0.00001 mm were one set or fell apart. Now rows are one pattern if they fit the tolerance for the pattern's whole size, and holes linked by matches are one set.
  - In our 926 readable test files the order made no difference, so nothing changes there.
  - **Not covered:** a row whose gaps differ by up to about 2% can still get another pitch when it is read from its other end.

- **haecceity: two measurements went wrong where coordinates are very large (For #858).** Both took an area from products of coordinates about a point far away, which leave nothing, or a wrong rest, of a small area.
  - **`common_volume` with a prism:** far from the origin the volume of a prism wholly inside a solid came out too large, too small or 0, without a warning. A 1 mm prism gave 0 at 100 km, one of 0.008 mm at 1 km. `Prism::area` and `probe_volume` gave 0 too, and `fills_at_most` went wrong with them.
  - **`common_area` of two flat faces:** it could be wrong if the plane's stored origin lies very far from the face, also in a part that stands near the origin.
  - In our test files no volume moved. Of 66,788 common areas 41 did by more than 1e-9 of their value: by at most 2.8e-7 of it on faces smaller than 0.001 mm², and by at most 4.4e-7 mm² on larger ones. None became a refusal or the other way round, and no contact between placed parts was added or lost.

- **haecceity: `Part::bounds` panicked on parts with very short spline edges (For #969).** On an edge whose curve runs over a tiny range of its parameter, such as 0.000004 mm of a thread's edge, every sample between the ends wasn't a number. `Part::bounds` and `face_bounds` stopped the program there. Now such an edge gets its samples like any other.

- **haecceity: points beside a tip or a pole were on the wrong side (For #982, For #981).** `Classifier::classify` could tell points close to a cone's tip, a ball's pole or the points of a spindle torus as inside though they were outside, and the other way round, without a warning. What is built on rays, such as `common_volume`, could be wrong with it.
  - **Where:** beside the tip of whole cones, and beside the pole of balls and cones cut close to it or through it. On most solids within 0.03 mm; on large balls further out, up to 2 mm at a radius of 5 m.
  - **A ball cut just beside its pole (For #981)** could be read as a whole on the wrong side of the cut. One 0.000001 mm beside both poles was; now it is right. Its box from `Part::bounds`, `solid_bounds` and `face_bounds` was up to 1 mm off and is exact now. This cure is only for files written so exactly that a face's edges lie within 1e-7 mm of its surface. Others are read as before.
  - **Now:** close to such a point a face is read as seen along its axis, where nothing swings. On 607,587 points beside made-up cuts 24,456 were wrong before and 2,052 are now, and 18,881 had no answer and 168 have none now. 48 that were right are wrong or without an answer now, nearly all in files whose edges stray from their surfaces.
  - **Not covered:** solids whose edges stray from their own surfaces by more than their distance to the pole; a ball with a corner of its cut nearer to a pole than 0.002 mm and a thousandth of its radius together; and points within about 0.0005 mm of the tip of a cone cut less than 0.0001 mm beside it. In files with 6 or 7 decimals a few points within about 0.00005 mm of a cut through a pole can lose their answer.

- **haecceity: `common_volume` gives 0 for more solids that only touch (For #954).** The proof that they share nothing looked at one box round both. One cone, ball, torus or spline face anywhere in it, and there was no answer. Now that box is divided, and only the parts where both solids are near each other count.
  - **Who gains:** solids with cone-cut edges or a round groove that lie away from where they touch, such as a nut on a rod, or a ring that stands clear in a hole.
  - **Not covered:** such faces close to where the solids touch each other. And solids that stand askew to the axes: the boxes follow the axes and fit worse then. Turned about z both examples have their 0 at every angle tried. Turned about another axis they have it for a few degrees only, how many depends on the axis: about x at 5 degrees and not at 15.
  - **Only on plain faces:** a solid with a ball, torus or spline face is never taken as absent from a part, because such a face can be read on the wrong side, and the solid's own box with it. In our 947 test files the 32 questions without an answer stay so.
  - **Cost:** the two examples take 7 and 19 billion instructions; before, giving up took less than 1 billion. A question that still has no answer can take as much: at worst 22 billion more in our tests. On the 947 files these questions cost 1% less in all.

- **haecceity: `common_volume` measures more solids with round walls that dip into flat ones (For #954).** Beside a height where a round wall is only just touched, such as the lowest line of a wire, the slices of the measurement are so narrow that their sum could fail to settle, and the whole answer was `None`. Layers 1e-8 mm thick are left out there now, and what they can hold is counted against the agreement of two measurements in different directions.
  - **Who gains:** solids with round walls that dip into others or run through them, such as a grid of wires in its frame. In six of our own sets, about 14,600 files, 124 more questions have a volume. In our 947 test files the 32 questions without an answer stay so.
  - **How exact:** each such volume can be short by what its layers can hold: at most a millionth of the smaller solid. On 960 made-up questions with a known exact value none was off by more than a twentieth of that.
  - **Cost:** on the 947 files unchanged. A question that fails beside such a height can take much longer, also where it stays without an answer: at worst 102 billion instructions more in our tests, about 6 seconds. The number of lines it may use is limited, but each line costs more the more faces are near.
  - **Not covered:** cones, balls, tori and splines that are only just touched, a shared volume below a millionth of the smaller solid, and sums that fail to settle elsewhere. No volume that was given before changes. `fills_at_most` goes by the same volumes, so it can now be true where it was false for want of an answer.

- **Holes and counterbores give their depth unrounded too (For #968).** `depth` has two decimals, so a hole drilled again from it could leave a thin skin: 1.46 for 1.462034 mm. The new `exact_depth` beside it is the same span, unrounded, on each hole and on its `cbore`, `spotface`, `outer_steps` and `far_steps`.
  - `depth` keeps its value, and fingerprints, correspondence and patterns still go by it.
  - **If you compare whole records,** you will see a new key, whose last digits can change when the part is moved.
  - The dimensioning plan still states the depths it did.

- **haecceity: a box could be too small beside the seam of a closed surface (For #951).** The search for a face's furthest point stopped at the end of its surface's parameters, also where the surface closes on itself and the face goes on. `Part::bounds`, `solid_bounds` and `face_bounds` could then be short on that side, without a warning: by 0.047 mm on one side of half a lemon-shaped body. Only turned and spline faces can be affected.

- **haecceity: distances to a closed spline face could be too large beside its seam (For #994).** The search for the nearest place stopped where the surface's parameters end, also where the surface closes on itself and goes on. `FaceProbe::distance` was then too large in a strip beside that line, without a warning, also for points on the face itself.
  - **How much:** it grows with the part. On two made-up shapes up to 0.05 mm at a radius of about 1 mm, 0.3 mm at 10 mm and 3 mm at 100 mm. In our test files up to 0.85 mm, on a real part 0.72 mm.
  - **Now** the search goes on across the seam. Of 25,924 places on closed faces of our test files, each on the body by OpenCascade too, the distance was too large at 2,008 and is at 78 now, all on one face of a made-up shape. Of 690,576 distances to points round curved faces 16 changed, all to smaller ones. Two of these were too small before and are a little more so now, by 0.007 and 0.09 mm, on faces that are read in the wrong place (#992).
  - **What else it changes:** a PMI target point beside a seam, which was on no face, is found on its face. Patterns of curved faces and the comparison of congruent parts measure with it too.
  - **Not covered:** only one nearest place is still sought. Where a curved spline face has several, such as on both sides of a hollow, its distance can still be far too large, without a warning (#876). So can it beside a point where the surface closes up, on an offset face far from the origin, and where a face reaches less than 1% of a turn past its surface's end. A face that is read in the wrong place (#992) gives wrong distances as before, and the search now reaches more of the wrong place: on a made-up tip with a quarter cut out two distances that were right came out too small, by 0.8 and 0.6 mm.

- **haecceity: a ball's face without a full seam could be read as the piece that is cut away (For #933).** **If you use `common_volume`:** two solids could be told to share nothing, 0, though one lay inside the other, because one of them has such a ball. If a file bounds a ball by circles alone, such as a bead with a bore, or a ball with a flat, or has only a point at one of its poles, the face could be taken for the rest of the ball. Open CASCADE writes some balls with a flat and a bore so. Points inside were told as outside and the other way round, distances, shared volumes and the face's box were wrong, and drawings had false lines, all without a warning, while the solid's volume was right. Now the face's area decides which of the two pieces it is.
  - **Where exactly half the ball is left,** the two pieces have the same area, and the outline's direction decides. That was wrong for what lies between two flats, such as a 10 mm ball 5 mm thick.
  - **Not covered:** a mesh of such a face can still be of the piece cut away, or be refused. A solid written inside out stays as it was. If only the ball's face is written the wrong way round, the file describes another body, and the ball can now be read as that one where it was right by chance, without a warning. In a few files `common_volume` gives no answer more often than before, where the right one is 0.
- **haecceity: a side of a ball's outline could be missing in drawings (For #999).** If you draw a ball knob, or a ball with a flat, that Open CASCADE or a program built on it wrote, a part of the ball's outline could be missing, without a warning: up to more than a third of it. It happened where the ball's own axis lies across the stem or flat or askew to it, and the file has no edge from pole to pole. Now the outline is looked for on the whole ball. Pins, cones, rings and whole balls had their full width before.
  - **Not covered:** small gaps in a ball's outline can remain, in views and sections, up to about a tenth of its radius.

- **Two openings in line are one slot only if nothing is left between them (For #998).** Where something crosses a slot, its two arms are read as one slot. That was also done where up to 1% of the gap was material, such as a floor 0.129 mm thick under a 6 mm deep pocket between two openings: one slot of 20 mm was given for two of 8 mm. Near 1% the last digits decided, so the same part could give one slot or two after it was moved. And a floor or skin of up to 0.1 mm wasn't seen at all.
  - **What you get:** two slots, if the floor or skin between them is thicker than 0.001 mm, wherever the part lies. Nearer than that a floor can't be told from the rounding of a file with few decimals, which mustn't split a slot that is one. Where rounding leaves no answer at all so close to the floor, it is asked 0.1 mm off it, as before, and a floor up to that thick stays unseen there.
  - **Not covered:** two openings with rounded ends can still get the full-length slot as well, beside the two short ones, as before. And a rib of up to 0.1 mm along a side wall of the gap (at most a quarter of the slot's width) still isn't seen, because a slot's width is rounded and its walls may lean a little.

- **New in Rust: features from a triangle mesh (For #985).** An STL, or a STEP file written from one, has a flat face for every triangle, so no holes were found. `quiddity::mesh` turns a clean mesh into planes, cylinders and cones, and recognises that: `recognise_stl_bytes`, `recognise_triangles`, and `recognise_faceted_part` for a part with mesh solids. See [docs/meshes.md](docs/meshes.md).
  - **Only on request.** `recognise`, the evidence, the plan, the command line and Python read every file as before.
  - **Sizes are estimated:** records on converted faces have the new status `estimated_from_mesh`, never `verified`, and the document says `mesh_estimated`. Their face numbers are the converted part's; `conversion.sources` leads back to the triangles.
  - **Not covered:** balls, tori, freeform surfaces, and noisy or open meshes are refused with a warning. A true polygon of up to eighteen sides is read as round, with a warning.

## 0.7.7 (2026-12-30)

**For users of 0.7.6.** Slots and pockets that were missed, and some wrong answers around balls and tori put right.

- **What you must do.** Nothing for most. No format has changed. Manifests written by 0.7.6 must be made again, as after every release. If a Python program of yours turns warnings into errors, it now stops at a part with a face or edge that couldn't be read.
- **What you gain.**
  - Many more slots and pockets are found where a CAD system wrote a flat wall as several faces.
  - The outside of a raised rim with an opening is no longer read as a pocket.
  - Many more solids with an apple- or lemon-shaped face (a spindle torus) are read right inside, and whole turned balls are no longer missing from drawings.
  - `quiddity evidence`, `quiddity fingerprints` and the Python functions warn of a face or edge that couldn't be read.
- **What you lose.**
  - `common_volume` gives no answer beside a face that couldn't be read, also where the answer was right.
  - A few slots and pockets with divided walls, in parts turned out of the axes and written with 6 decimals or fewer.
- **What reads differently.** Parts with divided walls: a pocket can move from `prismatic_pockets` to `pockets` and lose its entry in `section_recesses`, so check stored feature references there. In our 947 test files and the 4,862 conformance files none moved.
- **What is still wrong.** Some balls and tori give a wrong shared volume, mostly 0, without a warning (#976): faces that lack a full seam, and apple- or lemon-shaped faces in files with rounded coordinates. On 5,620 made-up solids 0.7.6 gave 13,957 wrong answers: 11,578 of them are still wrong, 1,675 are right now and 704 are refused; 176 that were right or refused are wrong now, and 50 right ones are refused. Real files have balls and tori without a seam too, some NIST parts among them. We checked the 54 such faces in 10 real files closely, and all 1,916 solids with a ball or torus in our files more coarsely: no shared volume beside a face without a seam was wrong on a real file. A ball cut right beside its pole can also be read on the wrong side (#981); one conformance file is.
- **What is still missing.** A slot or pocket whose wall is divided into faces that together don't fill one plain rectangle can still be missing, or get a wrong length or depth. Two solids that touch at cones, spheres, tori or spline faces often get no shared volume. No answer means not known, never zero.
- **Time.** As 0.7.6: recognition of six large parts takes at most 0.04% more instructions.

- **The outside of a raised rim is no longer read as a pocket (For #977).** Where a rim or a tube stood on a face of a solid and had an opening in it, its outside walls could be read as a prismatic pocket, without a warning: whether they were depended on whether one test point fell in the opening. Now such a ring is left out if beside its walls the material lies inside and the air outside, and nowhere the other way round. On about 7,000 made-up parts all 928 false pockets are gone and no real one. Other records can take the false one's place, such as the step levels a plain pad has too. A false pocket can stay on a surface body and in a file with a face missing.

- **Slots and pockets with divided walls are found (For #714).** Some CAD systems write one flat wall as several faces. Quiddity joined them only where straight, square cuts divided the wall in one direction.
  - **Wrong before, without a warning:** where the dividing edge was askew or a spline, or the wall was divided both ways, a slot could be missing, or read as channels or as pockets half as deep. A pocket with divided walls and floor was read as a prismatic pocket only.
  - Now the faces count as one wall if together they fill one plain rectangle and the wall across is whole too. **Not covered:** other divided walls are still read face by face, for example where a slot or pocket goes on in a deeper one. Such a slot or pocket can still be missing, or get a length or depth that ends at a joint.
  - **Turned parts written with few decimals:** of the slots and pockets that are read without divided walls, 127 of 161 are now read with them at 6 decimals (61 before), and all at 7. At 6 decimals or fewer, a few that were read before are now missing: 19 against 447 new ones in our tests.
  - A prismatic pocket's `sides` and `section` no longer count the joints in a divided wall as corners. Some openings right through a part, their walls divided askew or along a curve, were read as prismatic pockets and no longer are.
  - A four-sided pocket with divided walls that was a prismatic pocket is now in `pockets`. It loses its entry in `section_recesses`, which had the right size but called it hexagonal or polygonal; the full document lists a refusal instead.
  - A pocket whose floor is divided too is found with its size, but its floor is still listed as a step level as well, and its end walls can be too.

- **More commands and Python functions warn of a face or edge that couldn't be read.** Features near one can be missing or wrong. `quiddity FILE.STEP`, `quiddity correspond` and `quiddity serve` warned already.
  - Now `quiddity evidence` and `quiddity fingerprints` print such a line on stderr too. `fingerprints` also prints the other warnings of `quiddity FILE.STEP`, such as a missing part frame. The JSON and the exit codes don't change.
  - In Python, `recognise`, `recognise_product`, `recognise_products`, `recognise_with_evidence`, `evidence`, `fingerprints` and `correspond` raise one `UserWarning` for such a part. **For programs that turn warnings into errors:** such a part now stops them.
  - The line from `evidence` and `recognise_with_evidence` names at most ten faces and ten edges; `quiddity FILE.STEP` names them all.

- **haecceity: solids with a spindle torus face were read wrong inside (For #915).** Such a torus (major radius smaller than the tube radius) crosses itself, and rays also counted hits on its inner sheet, which is no part of the face.
  - **Wrong before:** points inside such a solid could be told as outside, and the other way round. `common_volume` could give a wrong volume, also 0 for a block wholly inside the solid, without a warning. So could what is built on these two.
  - **Which shapes:** faces whose tube radius is more than twice the major radius, faces that run to the torus's axis, and all with a negative major radius, where rays also missed the ends of the face. Ring and horn tori aren't affected.
  - Volumes, areas and centres of gravity of such solids were right and don't change.
  - Such a solid written inside out, or with only that face's sense wrong, is now repaired like others. Many of these had no volume before; now they have one, and `input_repairs()` names the repair.

- **haecceity: turned balls were missing from drawings.** A ball bounded only by its seam got a parameter range without width from `uv_bounds` where the seam's angle at the pole came out by rounding: on most turned balls, and on those in files with few decimals. In 0.7.6 and before, at least since 0.7.2.
  - **Missing before, without a warning:** the ball's outline in hidden-line views, and its outline in sections. Balls with cuts could lose a part of theirs. Meshes were right.
  - **Wrong before:** `common_volume` for a whole apple or lemon (a spindle torus as one face) and another solid could be 0 or the whole of the other solid. Such pairs may now get `None`: they are refused, not measured.
  - `uv_bounds` now gives such faces their whole range. For a spindle torus as one face it runs from pole to pole. A turned profile with such a face now ends on the axis; it ended up to 0.07 mm before it in our tests.

- **haecceity: no shared volume beside a face that couldn't be read.** Where the reader can't resolve a face, `common_volume` and `fills_at_most` went by its edges alone, and a round face bulges past them.
  - **Wrong before, without a warning:** in our tests with such a face, 0 instead of 2.2 mm³ inside a ball, and 9.9 instead of 4.8 mm³ across a ball void.
  - Now `common_volume` is `None` and `fills_at_most` never true if either solid has such a face, wherever it is. **Right answers go too:** beside flat and cylindrical faces they were right in our tests.
  - **Still wrong, as in 0.7.6 (#976):** some balls and tori give a wrong volume, mostly 0, or a wrong "empty", without a warning. These are faces that lack a full seam, also when written as a surface of revolution, and the face of an apple or lemon (a spindle torus) in a file with rounded coordinates, even with its seam. Real files have balls and tori without a seam too; in our check none of them was wrong. On 5,620 made-up solids 0.7.6 gave 13,957 wrong answers: 11,578 of them are still wrong, 1,675 are right now and 704 are refused; 176 that were right or refused are wrong now, and 50 right ones are refused.
  - Recognition goes on as before in a part with an unread face: it can miss or misread features near it.

## 0.7.6 (2026-12-29)

**For users of 0.7.5.** Volumes that were missing, and a crash fixed.

- **What you must do.** Nothing, unless a program of yours reads `refusals[].entity` in assembly manifests: for a closed edge that can't be read it is now the edge's number, not the product definition's. No format and no function has changed. Manifests written by 0.7.5 must be made again, as after every release.
- **What you gain.**
  - A file with malformed B-spline knots no longer stops the reader.
  - Some solids with spline faces have their volume and area again, as in 0.7.3.
  - `common_volume` answers more often for two solids with cylinders in different directions, above all where they only touch: a tab in a slot, a tube end on a tube.
- **What you lose.** Where a file's B-spline knots are malformed, an edge or face that was silently read wrong is now listed as unresolved. With such knots on a closed edge the whole file is refused; 0.7.5 read some of these files in part. `quiddity manifest` refuses only the product.
- **What is still missing.** Two solids that touch at cones, spheres, tori or spline faces often get no shared volume. No answer means not known, never zero.
- **Time.** Recognition of six large parts takes 0.2 to 0.4% more instructions; one small stepped shaft takes 46% more, 0.9 instead of 0.6 billion. A question about two solids can take longer than before if 0.7.5 had no answer to it: up to about 6 s for the proof that they only touch, and up to about 10 s where many curved faces cross. Two pairs in a motorcycle shock absorber go from almost nothing to 60 and 73 billion instructions, about 3.5 s, and still have no answer.

- **haecceity: malformed B-spline knots no longer stop the reader (For #947).**
  - **Crash before:** an end knot repeated more than degree + 1 times stopped the whole read with a panic. So did some valid splines, whose domain ends inside the knot vector on a repeated knot; those are now evaluated.
  - **Silently wrong before:** with other malformed knots (too many repeats at the start or in the middle, or knots that decrease), an edge was read as a curve that covers only a part of it. That also happened where a `TRIMMED_CURVE`, a `COMPOSITE_CURVE` or a swept surface uses such a spline.
  - Now such an edge or face is unresolved, as with other geometry that can't be read: `unresolved_edges()` and `unresolved_faces()` list it, and `quiddity recognise` prints a warning. With such knots on a closed edge the whole file is refused; 0.7.5 read some of these files in part. `quiddity manifest` refuses only the product. The error names the edge and says that its B-spline can't be used.
  - In a manifest, `refusals[].entity` for a product refused over a closed edge that can't be read is now the edge's number; it was the product definition's. The product is in `products`, as before.
  - A knot repeated degree + 1 times in the middle is still read if the two poles there are one point, to 1e-6 mm.
- **haecceity: some spline faces have their area again (For #952).** Since 0.7.4, some faces that cover a whole B-spline surface had no area, and their solid no volume, where an edge was stored backwards or with its knots over another range than the surface's. Where the usual measurement refuses such a face, the edge is now recognised as the surface's own side.
- **haecceity: `common_volume` measures more solids with crossing cylinders (For #954).** Two tubes or channels mitred at a corner often had no answer in 0.7.5, because the measurement stopped at its line limit. The limit is now 2,000,000 lines, as for one curved solid. A question that still has no answer can take much longer: up to about ten seconds in our tests.
- **haecceity: a spline face keeps its area where an edge differs from it in the last digits (For #959).** Since 0.7.4, a face with very narrow knot spans had no area, and its solid no volume, if an edge's poles differed from the surface's own side by as little as 2e-15 mm. Differences of round-off in a spline edge's poles, weights or ends no longer count.
- **haecceity: `common_volume` answers both ways round (For #954).** For two solids it could give a volume when asked one way and `None` with the two changed over. After a `None` it now asks the other way itself, if both solids are whole, have a known volume and are on average thicker than 0.0001 mm. Answers given before don't change. A question that still has no answer can take longer.
- **haecceity: a spline face keeps its area where the file writes one of its edges as a curve of its own (For #959).** Since 0.7.4, a face with very narrow knot spans had no area, and its solid no volume, if one edge had other knots than the face's own side there, though it ran only 2e-9 to 4e-9 mm beside it. Such an edge now counts as the side if the strip between the two is proved to be at most 1e-8 mm wide on average, in every piece, and at most 1e-8 of the face's area. One edge per face. Only faces that had no area before are measured this way.
- **haecceity: `common_volume` proves that many solids which only touch share nothing (For #954).** 0.7.5 often gave `None` for two solids with cylinders in different directions that touch in several places, such as a tab in a slot or a tube end on a tube. Many now get 0; all faces near both must be flat or cylindrical. It is a proof, not a sample: where it can't be shown, the answer stays `None`. A question that ends without an answer can take up to about 6 s more. Such a 0 means that what they share is at most 2e-6 mm thick, measured at right angles from their faces: on 1 dm² of contact that can be 0.02 mm³. Beside edges it can hide less than 1e-8 of the smaller solid and 1e-3 mm³ more. Faces that lie on each other must do so to about 1e-7 mm, so parts turned out of the axes and written with 6 or 7 decimals may stay `None`. All this holds for the proof only, not for the older answer 0 where the solids' boxes don't meet: that goes by points on the edges and can miss an overlap up to about 2e-4 mm deep for each solid with spline edges, more where edges lie off their faces.

## 0.7.5 (2026-12-28)

**For users of 0.7.4.** Three things that 0.7.4 did worse than 0.7.3 are put right.

- **What you must do.** If a program of yours reads assembly manifests: a product can now have `"refused": true`, and then has no `faces` or `edge_count`. Look at `refused` first. Manifests written by 0.7.4 must be made again, as after every release.
- **What you gain.**
  - One damaged part no longer stops `quiddity manifest` for the whole assembly. The damaged part is listed as refused, with the reason, and the others can be read.
  - The volume two solids share is known again where straight edges are written as B-splines, and in many cases where the solids have cylinders that aren't parallel. Two measurements must agree there, which is strong evidence but not a proof. Solids that only touch are proved to share nothing where all their faces are flat or cylindrical.
  - Some wrong volumes of 0.7.3 and 0.7.4 are gone: a box or probe that met such B-spline edges could read far too much or too little.
- **What you lose.** A solid with a bent B-spline edge between two flat faces no longer gives any shared volume, because it could be wrong. No real part among our 947 test files has such an edge.
- **What is still missing.** Solids with many round parts crossing at an angle often get no shared volume. No answer means not known, never zero.
- **Time.** Recognising six large parts takes the same number of processor instructions as with 0.7.4, to within 0.2%. Asking all overlapping pairs of solids in our files for their shared volume takes about as long as before.

- **`quiddity manifest` refuses a damaged product, not the whole assembly (For #941).** Since 0.7.4 one malformed record in one product refused the file. Now that product is listed with `"refused": true` and without `faces` or `edge_count`, `refusals` gives the reason with `"damaged": true`, and the other products are listed and read as usual. The command exits 0 and prints one line on stderr for each such product. **A program that reads manifests must look at `refused`: the entry has no `faces` key.**
  - `recognise --manifest` writes the other products, records the refusal and exits 1; `--fallback-whole-file` isn't tried for a damaged product.
  - Every product that needs the damaged record is refused. The file is still refused if the damage is in the header or the assembly structure, makes any placement uncertain, or lies inside geometry that several products share, or if no sound product is left.
  - The whole read, such as `quiddity parts`, still refuses the whole file. The format stays `quiddity-manifest/2`, and the manifest of a sound file has no new fields.
- **haecceity: `volume::common_volume` and `fills_at_most` measure straight edges written as B-splines as lines (For #944, #861).**
  - **Wrong before:** where a box or probe meets flat faces that such edges join, the volume could be wrong, in 0.7.3 and 0.7.4. One box in a gusset read 2,698.3 mm³ instead of 2,738.0. In 24 brep-conformance files, 417 of 1,440 boxes read wrong in 0.7.4; all of them are now as with `LINE` edges. The volumes of whole solids (`solid_mass`) were not affected.
  - **Missing in 0.7.4:** between two solids that share nothing, such an edge beside a round face gave no answer instead of 0.
  - A spline counts as a line if its control points lie in order on its own chord, whatever its degree and weights, or if it lies within 1e-6 mm of the line that its two flat faces share. It must have no gap, and the edge's vertices must lie on it.
  - **No answer now:** a solid with any other spline edge between two flat faces, unless both lie in one plane. One such edge silences the whole solid, because it could make any of its volumes wrong. Asked over a whole assembly at once, it silences the assembly; asked solid by solid (`Classifier::for_solid`), the other solids keep their answers. None of our 947 test files loses a feature or an answer to this.
- **haecceity: `volume::common_volume` and `fills_at_most` answer again for two solids whose cylinders aren't parallel (For #861).** 0.7.4 gave no answer there. 0.7.3 did, but often wrongly: for 265 pairs of made-up crossing rods it was right to 1e-5 on 17.
  - **A volume** is given where every round face near the overlap is a cylinder, all their axes lie at right angles to one common line, and two measurements along different directions agree to a millionth of the probe. That is strong evidence, not a proof.
  - **Zero** is given only when proved, also where the solids touch: by a plane between them, or by a round wall with one solid inside and the other outside. Solids up to a few millionths of a millimetre deep in each other count as touching. The proof covers solids with only flat and cylindrical faces.
  - **Still no answer** in every other case: cylinders whose axes have no common line at right angles to all of them; a cone, ball, ring or spline face near the overlap; or a spline edge there, such as where two cylinders of one solid meet. Often also thin-walled tubes and parts with many round pins at an angle, and volumes within a millionth of none or all of the probe.

## 0.7.4 (2026-12-26)

**For users of 0.7.3.**

- **What you must do.** If you read quiddity's JSON or keep its fingerprints: the documents are now recognition/7 and evidence/2, freeform faces point to one shared list of groups, and fingerprints are /6. Earlier readers refuse the new output; `correspond` still reads fingerprints /4 and /5. If you stored references to features, check them when you recognise those parts again: `correspond` reads `changed` on some, mostly because 0.7.4 finds features that 0.7.3 missed.
- **What you gain.** Many volumes and areas that 0.7.3 gave wrongly, for solids that don't close, folded spline faces and overlapping holes, are now right or refused. On 75,403 made-up faces, built to be difficult, 10,686 areas were wrong in 0.7.3 and 1,320 are now. 2,537 areas are newly right; 8,274 wrong ones are no longer given, but neither are 8,870 right ones. What is still wrong stands under Known faults. Points are placed inside or outside better than in 0.7.3 on 39 of our 947 test files and brep-bench's 614 parts with spline faces, 16 of which were read as wholly empty; one made-up part is worse. Few of those points lay close to a pole (see #931 under Known losses). Holes in torus faces that go all the way round are holes. Some curved solids have a volume for the first time. Several features no longer depend on the last digit or on where a face's outline starts. On 1,000 supplier CAD models (NX exports, not public), 6 areas and 6 volumes are new; this was measured shortly before the release, on code that differs only in how a part's own frame is found.
- **What you lose.** On the same models 41 areas and 23 volumes that 0.7.3 gave are missing, and a few pockets and chamfer corners; some step levels are now read as risers. See Known losses. A missing area or volume means not known, never zero.
- **Time.** On six large parts, recognition takes between 17% fewer processor instructions than with 0.7.3 and 8% more. Measuring all their solids directly takes 9 to 38% more, because every curved piece is now checked a second time. These figures can shift by 2 to 7 percentage points with how the compiler arranges the program. Plates with very many holes gain most: one with 1,024 holes takes less than half the instructions (0.45), one with 100 about the same (0.90 to 1.04). Recognising a part can take longer where its frame comes from a second walk, because a spline face has no area beside a very narrow knot span (#907).

**Against 0.7.3, measured directly.** Of 926 readable corpus and fixture files, 41 read `changed` when a result saved by 0.7.3 is matched against 0.7.4's; three of those read `changed` against themselves too, so 38 come from the upgrade, 24 of them corpus files (cgb202, cgb203, cgb217, cgb242, cgb243, MFCAD++ 467, 483, 808, 10020, 10103 and 11512, NIST CTC-04 rd and AP242, CTC-05 rd, FTC-09 rd, FTC-10 rb and AP242, FTC-11 AP242, STC-09 AP242, STC-10 AP242, impeller, pillow-block, saddle-support, sm-hanger). None of these parts has changed. On 35 of the 38 the reason is a feature that 0.7.4 finds and 0.7.3 did not. 30 of the 38 gain an exact half round (`cylindrical_profiles`), hollow like a pocket's rounded end or raised like the round end of a lug; any part with one can be affected. No feature of 0.7.3 loses its match: seven change family (on cgb217 a turned step becomes a boss, on the fixture spoked_rim six bosses become turned steps) and two change a size (a step on cgb217 and a step level on cgb203). Check stored feature references when recognising stored parts again.

### Changed

- **Format change. Freeform faces now share one continuity group list (#736).** Recognition/7 and evidence/2 write each group once in `continuity_groups`. Each face gives its `continuity_group_id` instead of a `continuity_group` list. Direct links are unchanged. For 1,024 connected faces the two documents together write 2,048 member indices, down from 3,145,728. Fingerprints move to /6 so earlier readers refuse the new recognition output. `correspond` still reads /4 and /5. In Rust, `FreeformSurface::continuity_group` is now filled only on the first retained face of each group and is empty on the others; look a face's group up by `continuity_group_id` in the document's `continuity_groups`, or with `RecognitionDocument::continuity_group`.
- **Faster.** None of these is meant to change a result, and none did on the test files it was checked on, for most of them all 947.
  - Recognition: slots in a comb of many openings (#700) and collinear slots with material between them; many separate bodies or planar walls (#692); patterns in long rows (#695); floor readings on parts with many flat faces (#696); plates with many angled walls or faces (#698) or edge rounds; constant-section passages and many-sided flat faces (#701); passages found both from their walls and from their openings (#766); fine grids for enclosed chambers (#703); the choice of a part's frame.
  - haecceity: volume probes beside many flat faces (#694), distant bores (#699, #739) and tilted pocket floors (#738); box probes through a plate's window (#721), which can now also be proved empty where that was not possible before; trimmed B-spline faces with one dense side (#744); single faces of a closed solid (#697); validity checks on parts with many bodies, holes or fine loops (#705); inside/outside on solids with many faces (#702).

### Added

- **`Part::solid_gaps` tells how far a solid's faces are from closing.** It gives the widest gap between a face and one of its edges in mm, the furthest a corner lies from an edge that ends at it, the share of the solid's area taken by the thin strips that bridge the gaps, and how many edges could not be measured. The widest gap is measured at some points of each edge, so a narrow peak between them is missed and it can be too small. On a very thin bent sheet it can also be too large. The share is the number haecceity compares with its limit of 1/500 before it gives a volume. It answers for solids whose volume is refused too. The share can be absent: that means it is not known, never that there is no gap. It doesn't decide by itself whether there is a volume, because other checks can refuse one with every gap small.

### Fixed

#### Wrong or missing answers

- **haecceity now refuses the volume, centre of gravity and inertia of a solid whose faces don't close.** It bridges small gaps between neighbouring faces with thin strips. When a face was missing, or the strips didn't close the gaps, it still reported a volume, which could be wrong. It now returns nothing if too much is left open for the solid's area, if strips that don't close the gaps could be worth more than 1e-4 of its volume, if the strips change the volume by more than 1/50, if they change it by more than 1e-4 and don't run to the nearest points of their faces, or if they take up more than 1/500 of the solid's area. A cavity's own volume is withheld at 1/50 of that volume or 1/1,000 of the cavity's area. `solid_mass` then gives no area for the solid either, but areas and moments of single faces are still reported unless the face itself is refused (see the entry on thin folded spline faces), and recognition finds the same features as before, but body keys, the numbers of hole patterns and the own frame of a nearly symmetrical part can come out differently. A solid that consists of a single open face no longer has a volume; it used to be 0, or a number that depended on where the face lies. Openings that cancel each other are not caught by this; most missing faces are, by the next entry. Where the strips nearly close a solid, haecceity adds them up once more, exactly, with a limit on the work. Some right volumes are refused too (see Known losses).
- **haecceity now also refuses the volume of a solid with a face missing where what is lost cancels out (For #844).** A bore without its wall, or a box without two opposite sides, looks closed when only the directions of its faces are added up, so it still got a volume, and a wrong one. haecceity now looks at the edges: a missing face leaves its neighbours' edges with only one face. In a file where every face draws its own edges, an edge passes if another such edge runs beside it, and if what lies between them is at most 1e-5 of the solid's area and could be worth at most 1e-5 of its volume. `solid_mass`, the centre of gravity and the inertia then give nothing, and `quiddity brep` says why on stderr for a solid without a volume, for example "edge 3 has only one face". Its report and exit code are unchanged. **Known miss, as in 0.7.3:** in a file where every face draws its own edges, a lost face still goes unnoticed if very narrow faces run along all its rims and what is lost cancels out. The volume is then wrong: by 0.76% for a bore with 0.02 mm chamfers in our tests, and by a third for a small box without both ends.
- **haecceity now refuses to report a planar face's area and its solid's mass when it proves that holes overlap or extend outside the face.** Holes that only touch are allowed if the file's coordinates are exact enough. Recognition can still return a [`body_key`](docs/recognition-7.md#body-keys) for matching. Its `volume` and `area` may be wrong when mass is refused. Never use them as measurements. Two loops of 1,024 straight edges each can exhaust the overlap check's work limit. So can closely spaced loops with only 37 spline edges in total when each has 64 spans. If the check runs out of work, an overlap can go unnoticed and the face keeps its previous area.
- **haecceity: a hole in a torus face that goes all the way round both ways is a hole (For #885).** 0.7.3 has the fault. A ring written with its two seam edges and cut by a notch, a drilled hole or a joined rod counted the opening as skin. Points in the opening or in the solid behind it could be classified wrongly or as `Unknown`, rays met a wall that is not there, and `FaceProbe::distance` gave 0 in the opening. `common_volume` with a box or another solid beside or in such a ring could be refused or badly wrong, by up to 13 mm³ in our tests, even where the two share nothing; recognition uses it. The same happened to an ordinary torus patch with a hole whose loop is written a turn away: the whole torus counted as the face, and `turned_steps` on that solid could get `body_bounds` that were too large. The face's area and the solid's volume were right and are unchanged.
- **haecceity: `volume::common_volume` and `fills_at_most` no longer call a probe empty or full without proof beside free-form faces, or beside cones and tori tilted against each other (For #861).** In 0.7.3 a box or prism beside such a face could read exactly empty or exactly full when it was neither: on one block, 49 mm³ under the top of a dome read 0. Empty and full are now given only when every such face is proved clear of the probe. Any other volume needs two measurements along different directions that agree to a millionth of the probe; where they do not, there is no answer.
- **haecceity: `volume::common_volume` and `fills_at_most` no longer miscount where a sample line runs along an edge of a flat-faced solid (#760).** Both shapes have to be closed and have only flat faces and straight edges; curved ones are unchanged. The answer was wrong by as much as a third of the volume, and `fills_at_most` could say yes where the share was over the limit. No recognised feature changes on our test files.
- **haecceity: `volume::common_volume` and `fills_at_most` count material inside the probe once where a part's solids overlap (#770).** Two bars filling a 2,400 mm³ box read as 1,200 mm³. Points inside both solids now count as inside, and classifying a point against the whole part, as section views do, counts it as inside when it is inside any solid. A solid probe must select one solid. We can measure separate many-sided prisms even when their boxes overlap, and complete spheres, cones, tori and tilted cylinders beside a block inside a box probe. We add their volumes only if we find a separating plane for each pair in the probe. The union calculation still requires curved faces to be coaxial cylinders on one side, parallel to a sampling axis. It allows 32 local planes where solid boxes overlap and 65,536 sampling lines per pass for overlaps or curved faces. If neither method can measure the volume, `fills_at_most` returns false, unless the limit is 0 and each solid by itself is proved to leave the probe empty. No recognised feature changes on our 947 test files.
- **haecceity: `volume::common_volume` and `fills_at_most` no longer read 0 for the tip of a sphere, cone or torus between the sampling lines, and measure crossing cylinders (#779).** A box holding the small end of a sphere, a cone apex or a torus could read 0, or `fills_at_most(probe, 0)` say empty: 0.000313112 mm³ of a unit sphere read 0. The sampling now breaks at the analytic contacts of spheres, cones and tori with the probe, and at the junctions of crossing cylinders of equal or unequal radius, at any angle and with offset axes. A piece too small to resolve keeps the coordinate-floor answer. Of 22,556 checks against independent references 56 are refused, and 2,848 read 0 although a very small piece is there; the others are right. No recognised feature changes on our 947 test files.
- **haecceity: `volume::common_volume` and `fills_at_most` no longer miss the tip of a tilted cylinder that falls between sampling lines (#771).** A box holding only the end of a radius-1 cylinder tilted along (0.8, 0, 0.6) read 0 mm³, and `fills_at_most(probe, 0)` said empty; the exact volume is 0.000114344 mm³. For a single solid, the sampling now also breaks where a probe face crosses a cylinder's rim or touches it, and at the height extremes of an oblique cut through the barrel. Tilted solid and hollow cylinders cut by boxes from x = 7.5 to 8.58 now agree with the exact value to 1e-6. On about 1,600 compared cases with OpenCascade or exact references, none is worse than before, and 79 false "empty" answers are corrected. No recognised feature changes on our 947 test files.
- **haecceity: `volume::common_volume` counts only the material inside a probe that sticks out of the solid (#775).** When the part inside was full, it returned the probe's whole volume: 3.75 mm³ instead of 0.75 for a box mostly outside a plain block. `fills_at_most` could answer false where the share was within the limit. 0.7.3 and earlier do this. No recognised feature changes on our test files.
- **haecceity no longer reports the area of a thin folded spline face when it may have followed an edge on the wrong side (For #815).** On a sheet folded back on itself, the points it projects an edge to can land on the other side, and most of the area can be lost: 0.00025 mm² was reported for a sheet 0.05 mm thick and 20 mm wide. Many of these faces are now measured right. Where the points stray from the edge, or the area doesn't fit the edges, the face has no area, no moments, and its solid no volume. On narrow folded sheets whose file has an edge on the wrong side of the fold, the file contradicts itself and no area is right. Of 936 made-up ones, 0.7.3 gives an area for every one; now 504 get none, and 432 still get the area of the whole sheet, which is wrong. On very thin or nearly closed free-form faces the area can depend on how the part lies, and can then be wrong; less often than in 0.7.3: of 400 made-up files that are right as they lie, 23 get a wrong area in at least one of four other positions, in 0.7.3 55. On a few faces an area can still be found after the moments were asked for, and it can be wrong, as before. On some faces that stand up beside such a sheet the area can still be slightly wrong: by about 1e-7 of it at most, except for two cubic faces 0.01 mm wide in our tests, which are off by 1.5e-5.
- **haecceity no longer counts a folded layer the wrong way round on evenly knotted spline patches (For #815).** Corrects 0.7.3: on a whole B-spline face with evenly spaced knots (no span shorter than half the longest, so also a single span each way) that folds back over itself, the published area was too small, by 40% on a sheet folded along a knot line at a third of its width and by all of it on one folded in half. Both are now measured. The volume was mostly right, because the layers cancel, but a face's share of it was wrong on 19 of 423 test sheets, by up to 38% measured against its area, mostly with the fold on or near a knot line. Very narrow smooth bends could lose a leg in the same way. Such a face is now measured by knot cell when its normal reverses between neighbouring points of a grid over the patch, and refused if that fails, as for a single span folded at 0.3 of its width. The grid detects folds and does not prove that there are none. One lying between its points is still measured as before. A patch with a side collapsed to a point, as at a pole or an apex, is not checked.
- **haecceity counts both layers of a spline patch that folds back over itself (For #815).** On a whole B-spline face with unevenly spaced knots, the area could be wrong: 0.7.3 is off by 2 to 18% on three made-up sheets, too large on two and too small on one. The surface normal is now checked on each knot cell. Where it isn't proven to face one way without a fold, a bound on what may be missed is charged to the face, which is refused if that could exceed 1e-9 of its area or would take too many cuts to narrow down. Not covered yet: faces whose outline has more than four edges, faces trimmed inside the patch and edges projected onto a folded patch. These can still miss a fold.
- **haecceity now refuses a spline face's mass and moments when boundary projection stalls too far from the edge at a fold.** A face of area 1/24 mm² previously measured 0.03794 mm². Two kinds are refused although their number may have been right: (1) a face is refused if Newton leaves a foot on the selected boundary at a fold (nearly parallel partials) farther from its point than min(1e-11 × max(control-net diagonal, largest absolute control-point coordinate), 1e-9 mm), whatever the cause, because a stall cannot be told from the others there: an edge lying off the surface by more than that, an on-surface edge that runs along the fold line or touches it tangentially (Newton converges only linearly), or round-off of a rotated part placed thousands of mm from the origin; (2) an optional side probe that stalls at a fold within reach of another boundary side (its clearance is not proved) is refused; the moment integrals that run after the mass is cached are refused by a stall the same way (#815)
- **haecceity: `face_mass` no longer reports 1 mm² for a rippled B-spline face of area 1.0019086 mm² (#769).** All 16 samples missed the slope. Even on quadratic faces, errors in two rules could cancel. With projected edges or declared pcurves, the inner integral now checks area and its first two moments at fresh points on both halves of a spline panel. Where the samples determine the weighted normal and weight polynomials, the check reuses them. Disagreement beyond tolerance causes refinement or refusal. Narrow linear knot spans can use local coordinates to preserve precision.
- **haecceity now measures the narrow-band B-spline square as 1 mm² from every starting edge (#764).** Two starting edges previously gave 0.875 mm². When the boundary follows the sides of a clamped patch with uneven spans or a straight profile, `face_mass` and `face_moments` can integrate each knot cell in local coordinates. This also covers some strips across a seam.
- **haecceity now measures the notched B-spline ridge as 0.960467718082484 mm² from every starting edge (#764).** Two starts previously gave 0.96 mm² and zero position flux. `face_mass` and `face_moments` split parameter curves and supported spatial trims at the knot lines, including curves that cross a band twice between samples. This also handles holes and trims along knot lines. A trim that cannot be verified on an isolated band can now return `None`.
- **haecceity: the centre of a flat face is right wherever its plane's origin lies (For #891).** `Part::face_centre`, which places chamfers, flats, plates, face anchors and more, cut every curved edge into 32 pieces whatever its shape, took its direction by differences, ignored gaps between edges, and summed about the plane's stored origin, so its error grew with the distance to that origin: 2.57 mm on a made-up 83 mm plate with a wavy side and the origin 1.2 m away. It is now the centroid the face's area is measured with. In 11 of our 947 test files 78 flat faces move by more than 0.001 mm, by up to 1.7 mm. A flat face that cannot be measured, such as one whose holes overlap, has no centre; where it can, its face anchor is still a point on the face.

#### Features

- **A slot or pocket is found although an arc of its walls is drawn in several edges (For #858).** A wall may be bounded by one arc, and the edges were counted instead. Where a round bar's seam ended on a slot's wall, the arc came in two pieces and the slot was missing. Edges of one circle that follow one another now count as one arc. Two arcs of one circle with a line between them are still two. Of our 947 test files only NIST's FTC 10 changes, in four of its five files: it gains two grooves, which were already found in the fifth, where the arcs are whole. In 1,000 supplier CAD models, not public, nothing changes. The kind of a feature can change too: a closed slot with a round hole in its wall, drawn in halves, was a prismatic pocket and is now a pocket, as with a whole circle. Only the walls of pockets and channels are cured: some section recesses, holes, blends and round blind steps and slots are still missed where their circle comes in pieces.
- **A groove or rounded edge of exactly half a turn is reported (For #879).** `cylindrical_profiles` took arcs strictly below half a turn, so the last digit decided whether an exact half round was there: the same groove could be found in one position and not in another. It now counts when each lip stands no more than 1e-6 mm past the diameter. A round end of a pocket or slot is reported this way unless the record of that pocket or slot already states its radius. Of 947 test files, 30 gain such profiles: seats, open round notches, pocket ends, lug ends, vane tips. Arcs of more than half a turn, and bores split into narrower faces, stay out, as do half turns drawn beside the solids, such as datum targets.
- **A turned part's steps no longer depend on the last digit (For #880).** A flat face level with the end of a cylinder could miss it by rounding and be measured against the wrong one. Such a face now starts a step unless something wider carries on just beyond it, and a rim carries on to the end of its own chamfer or round. So a rim round a recess is one step up to its edge, however deep the recess, if the edge has a plain chamfer or round; a hub standing slightly proud of a rim is a step of its own; and a hub level with a rim's sharp edge no longer hides the step that starts there. Before, some of these read as bosses, or as steps cut short, and the same part could change with its position. As before, a face counts as reaching a rim when it stops short of it by less than 0.5 mm plus 12% of its radius, so on a rim under about 12 mm across a shallow recess can still split it.
- **A cut corner between two square side walls, on a plate with broken edges, is reported with its own size (For #676).** A 20 x 20 mm corner cut off a 20 mm plate, with 1 mm chamfers round both rims, read 12.728 x 12.728: the chamfers above and below the cut were taken for its sides. This applies where both side walls lie on the main axes. Elsewhere (a plate standing turned on a larger body, or a side wall off square) nothing changes, and the size can still be wrong. The same goes for a cut face narrower than those chamfers, for one whose edges with the side walls are rounded, and for a cut that takes more than 45 % of the part's longest side. A plain wall between two edge chamfers can still be reported as a chamfer, on some turned blocks and octagonal bars with different legs than before.
- **A tilted chamfer is recognised whichever edge starts its face loop (#829).** The chamfer's direction came from the first of its two long edges, so a rounding error of a few nanometres in that edge could hide it. The direction now comes from the two faces the chamfer joins, and either edge can confirm it. Three things change in existing output. A direction whose first component is 1e-6 or less, often only round-off, may now point the other way along the same line, with its support spans mirrored. A chamfer within about 0.003 degrees of an axis that used to give an axis letter from some starting edges and a direction from others now always gives the direction. A chamfer with more than one possible pair of supports, such as one whose support is cut by a slot, is now refused from every starting edge; before, noise could let some starts report it.
- **An oblique through step with small angular errors is recognised (#672).** The floor, the wall, their shared edge, the far lip and the end faces may each be up to about 0.003 degrees off true; before, an error of a few billionths of a radian could hide the step. This applies only when the wall and the shared edge are both more than about 0.003 degrees off the main axes. Closer than that nothing changes, so a straight step with small errors is not reported as oblique. The step's corners must still fit its planes to 1e-6 mm as before, so on a part of ordinary size only much smaller angles pass.
- **A riser exactly on its area limit is found wherever the part sits.** A face across the whole width of a part is a riser when it covers at least 15% of the cross-section. A face that covers exactly 15% was found or not by the last digit of its area. It now always counts; the same margin of one part in a billion applies to risers that do not cross the whole part. Likewise, a face that ends exactly 0.5 mm short of the part's edge now always counts as crossing the whole part. Such a face, for example a shoulder with 0.5 mm edge breaks, can become a riser where it was read as a step level until now, and a small face that shared that level can lose its reading.
- **A 0.1 mm deep pocket on NIST FTC-11 is no longer missed (#763).** A face whose trimming edge strays from its surface could claim a ray crossing just past a corner, beyond a different, tight edge of the same face, beside the neighbouring face's own crossing. The odd count made the pocket's volume check refuse. Such a claim is now refused where the hit lies outside a straight, tight edge that meets the loose one at that corner. FTC-11 reports its eighth pocket (0.61 × 1.78 × 0.1 mm), and faces 26 and 36 are no longer unexplained. Nothing else changes on our 947 test files.
- **Tilted recesses and passages far from zero are no longer lost to direction rounding (#741).** At 21 m, rounding the run direction to six decimal places could move the feature by more than the allowed 0.002 mm. We now write extra places only when needed and check the positions again in file coordinates. On the reported part, `evidence` finds the recess in all 40 placements at 21 m, up from 3, and in all 40 with an extra 27° turn, up from 2.
- **A shaft keeps its bosses whichever edge starts an end-cap loop (For #828).** When the loop of a spline cap whose side collapses to a point started at that point, haecceity left the loop open in parameter space. The cap then appeared empty, the face-sense repair failed, the shaft's volume refused, and the shaft read as a counterbored hole. The loop is now closed there as it already was mid-loop.
- **A circular face pattern is no longer found by a lucky cut (For #881).** Faces are sorted into sectors by angle, and a cut could fall between angles that differ only by rounding. Faces a hair short of the cut were then dropped, so a part without a pattern could show one, and its fillets could be listed as blends. Cuts now fall only between angles more than 1e-7 radians apart, and no face is dropped.
- **`congruent` recognises a part's moved copy that it used to call different, and haecceity's distances to edges are corrected (For #875).** Comparing 56 real files each with its own moved copy, 13 were called not equal and are equal now. The cause was in `Part::edge_distance` and `FaceProbe::distance`, in 0.7.3 too. The search along an edge settled slowly or not at all: on a circular edge the distance was up to the circle's diameter too large from about two radii out, and by little (4e-7 mm in one test) nearer in, and on ellipses and B-splines it could end in the wrong minimum. `FaceProbe` also measured only the edge that owns the nearest sample, so beside a face's corner it could be several times too far. Lines and circles now have a closed form. On other edges the search proves that no nearer point is left, to within 1e-12 of the distance to the edge's farthest control point. Both functions return NaN where that can't be settled, `FaceProbe` also if the point or the edges aren't finite. The parameter `t` of `edge_distance` is now only where the search starts. Not covered: on a B-spline or offset surface with several feet, `FaceProbe` can still take one that isn't the nearest, and its documentation now says so.
- **Where a face meets another along its own seam, haecceity reads the turn the same whichever edge starts the face's loop (For #837).** `Part::arc` took the direction of the seam's first use in the loop, so the same edge could read `Convex`, `Concave` or `Unknown` depending on where the loop started, and differently with the two faces exchanged. It now takes the use that runs opposite to the other face's. The answer is `Unknown` where the edge is a seam of both faces, where the faces' loops and senses contradict each other in a way it can see, or where either face is narrower at an edge than about 1e-4 of its own size. It is also always `Unknown` at such an edge when either face lies on a B-spline or offset surface, including extruded and revolved ones held as B-splines. A fingerprint's neighbour turns can change on such a part.
- **Recognition keeps features and datum candidates when holes overlap.** NaN in Rust and `null` in JSON mean the overlap prevented measurement of `PlaneGroup.area` and affected entries of `face_areas`, `SheetFlange.area`, `SheetMetalBody.paired_area_fraction` or `ThinWallBody.paired_area_fraction`.
- **The reason a part without a plane or cylinder has no frame no longer depends on where it lies (For #815).** Whether a part has material was read from a volume that, on an open shell given as a solid, changed with the placement, sign included. It is now read from the solids' own volumes. A folded open sheet with no plane or cylinder is refused as `no-analytic-direction` instead of `no-material`. None of our 947 test files gains or loses a frame. An open skin with a plane or cylinder can still get a frame in one placement and none in another, as before.

#### Newly measured

- **haecceity reads a side extruded from a parabola or hyperbola, and a ball bounded only by points on its surface.** A `SURFACE_OF_LINEAR_EXTRUSION` of either conic was left unresolved, so the solid had no volume. It is now an exact patch, cut to the length the face needs. A sphere face whose only bounds are `VERTEX_LOOP`s was measured, but its solid was called invalid because no edge joins it to anything. It is valid now if those points lie on the sphere, and quiddity recognises it as a turned body, like a ball written with a seam. A file with such a ball as a void, written as a plain `CLOSED_SHELL`, was refused and can now be read.
- **haecceity: solids with a revolved hyperbola or parabola now have a mass, and a revolved whole ellipse no longer gives volume 0 (#787).** A `SURFACE_OF_REVOLUTION` of a `HYPERBOLA` or `PARABOLA` was left unresolved, so the solid's mass was refused. The trimmed profile is now an exact rational quadratic, revolved as other profiles are, where its edges match the conic, its axis and its rims; otherwise it is still refused. A face whose only loop is one half-ellipse edge used each way, as one writer gives a spheroid, covered the spheroid twice with opposite normals: volume 0 and twice the area. It now revolves the half the edge bounds. Hyperboloids of one and two sheets, paraboloids and an oblate spheroid from two writers now agree with their exact volume and area to 1e-11.
- **haecceity: solids with an `OFFSET_SURFACE` face now have a mass (#788).** Every offset face was left unresolved, so the solid's mass was refused. An offset of a B-spline, of a revolution or of an extruded ellipse is now evaluated as S + d·n̂ on its basis, with exact tangents, as its own kind of surface. It is refused where the basis normal could vanish or the offset could fold, and the solid is refused where a trimming edge lies further from the offset face than the file's precision allows. A shrunk elliptic cylinder, a thickened parabolic trough and a tray with a rounded floor now agree with their exact volume and area to 5e-10. Three files whose neighbouring faces are approximations are still refused.
- **haecceity: hollow spheroids and a box with a spheroidal cavity now have a volume (#786).** A closed B-spline or revolved face whose pole-to-pole seam is used both ways had a parameter range of almost zero width when classifying points, so every ray missed it and a void well inside read as outside. Classification and void placement now use the whole parameter rectangle, only where the face is proven to cover its entire surface. One writer puts eight corner patches of the outer shell into the declared void; the shells are now regrouped by their shared edges where that is unambiguous, and refused otherwise. Hollowed oblate and prolate spheroids and the grown box now agree with their exact volume and area to 1e-8. A void that really crosses its outer shell is still refused.
- **haecceity: a hemisphere shell whose sphere band carries two pole seams now has a volume (#786).** One writer writes a sphere band between two circles as one face with two loops, each with its own seam running up to the pole, so the seams lie outside the band and overlap above it. #619's check read the other loop's seam as an edge outside the cap and refused the solid. Where both runs are whole circles and each one's oriented cap strictly contains the other rim, the face is exactly the band between them and its cancelling seams are no longer tested; a flipped band, which selects two disjoint caps, is still refused. The three hemispheres shelled outward and open at the dome now agree with their exact volume and area to 1e-15. The side check also allows a rim off the sphere by up to the file's uncertainty, so a flipped band with slightly rounded rims is now refused rather than measured as the two caps outside it.
- **haecceity: two chamfered spheres and a drilled open-top block now have a volume (#792).** One writer keeps a planar face that a chamfer has shrunk to a point, as one closed spline edge whose control points all lie on its vertex; such a loop now contributes zero area instead of refusing the solid. Another writes one planar face whose four loops nest into two regions, a square band and a ring; when the usual outer-minus-holes reading fails, the face is now measured by nesting parity. Faces that the usual reading measures are unchanged.
- **haecceity: a solid whose void is written as a plain `CLOSED_SHELL`, or whose file has integers in REAL lists, is no longer dropped (#789).** Such files are not schema-valid, so step-io rejects them and the solid was lost. Where step-io rejects a file, haecceity now retries once: it wraps a `BREP_WITH_VOIDS` member that is a `CLOSED_SHELL`, and writes an exact integer in a REAL list as a real. The void's sense comes from its own signed volume. An open, disconnected or zero-volume void is refused. Files that read before are unchanged. Fourteen solids from one writer, and an enclosure from another, now agree with their exact or cross-writer values to 4e-11.
- **haecceity: a sliver with a backwards loop no longer makes `solid_mass` refuse a pocketed block.** One face of area 2.01 × 10⁻⁹ mm² disagreed with its own sense, putting eight spherical faces in doubt. A thin, bounded face on an open surface now keeps its measured integral without deciding other faces’ sides when its area and possible volume error fit within its share of a 1e-10 relative budget. Larger contradictions still cause refusal. For #791.
- **haecceity: `solid_mass` now measures an elbow whose bend radius is smaller than its tube radius (For #791).** On a surface of revolution, a point beside a pole could land on the opposite meridian and make a circular edge appear to wind half a turn. The side net now checks that the surface point matches the edge. The elbow with an 18 mm bend radius and a 20 mm tube radius measures 136053.43944 mm³ and 16109.13907 mm².
- **haecceity measures Open CASCADE's two Meissner bodies (For #790).** Their rounded edges are pole-to-pole strips of a whole circle revolved about a chord, and the circle crosses its axis inside a knot span. haecceity looked for poles only at knots, so it could count such a strip as a full turn and refuse it. It now finds these poles too, and a strip between two poles no longer counts as a turn. The check that an edge's samples follow the edge also accepts a fitted edge on the right meridian. This also corrects a wrong volume: brep-bench's ball swung across its own centre line (kentron) measured 59.33192 instead of 59.33319, 2.1e-5 too small. A cut lemon sector with such poles, previously 8e-9 of its area out, is now exact to 1e-14.
- **haecceity now measures a slot swung through a ring sector by a pin, in Open CASCADE's file (For #790).** The pin's rim, revolved, covers a zone of a sphere twice. Two faces on it were refused because projecting some of their edges landed on the other sheet. When projection lands there, such a face is now bounded by the file's own parameter curves, provided each follows the edge's selected curve to 1e-6 mm; otherwise it is measured or refused as before. A folded single-patch B-spline face now also measures when an edge's selected parameter curve is already the one on that face.
- **haecceity measures a small revolved cap and a face spanning two sectors whichever edge starts the loop (For #830).** The cap's rim could project onto the wrong side of the seam and lose a turn; on a closed spline face with a side collapsed to a point, a boundary point that stops at the seam is now tried again from its other end, which is kept only when it is closer by more than the file's tolerance. On the two-sector face, the boundary walk now closes the loop's full turn in the gap between sectors that runs against the face's sense, once the neighbouring faces have corroborated that sense.
- **haecceity now measures a coin turned about a line through its rim and a round-cornered pipe (For #790).** A clamped B-spline patch whose side has nearly parallel partials refused, because inverting points onto that side was singular. Such a face is now integrated as a whole patch, but only after every other route refuses and its four sides are proven to be the patch's own edges, so a partly trimmed face is still refused. A revolved circle that covers its sphere twice switched sheets while integrating; its sector is now measured from two corroborated meridians. The coin agrees with an independent 55-digit integration to 9e-11 and its turned face to 1e-16; the pipe agrees with its closed form to 1e-15.
- **haecceity now measures an elbow and two swept balls whose B-spline faces reach both poles.** On an open surface, the two sides of a loop can meet at a pole even when their parameters are far apart. Measuring these faces takes more work than refusing them. For #790.
- **haecceity now measures seven more faces of a swept torus (For #790).** Near a fold, many small errors in the inner integral could add up to more than the face allows. The retry now splits those panels further and checks their combined error against the same limit. One other face still prevents a volume measurement.
- **haecceity now measures a ring pushed past its fold and a gear cut by its pinion (For #790).** Near a fold, projecting an edge onto a ruled B-spline face can make its speed along the ruling unreliable. A retry can integrate along the straight rulings instead, checking the inner panels on both halves. The ring cut measures 1907.00212 mm³ and 1164.56867 mm² in both files.
- **haecceity now measures a whole B-spline ellipsoid with knots beyond the seam.** A face bounded only by a vertex can use the whole surface when its end rows still meet and the other two sides collapse to poles. For #790.
- **haecceity now measures lemons and spindle tori made by revolving a circular arc.** When the seam runs between the two poles and back, its arc identifies the sheet to measure. For #790.
- **haecceity now measures B-spline caps with a closed rim and a seam to a pole.** The rim and control points establish which part of the surface to measure, even when a cone continues past its tip. This recovers half an ellipsoid, hollow cones and the thin gap between two cones. For #790.
- **haecceity measures the notched and pierced blocks under folded B-spline patches (#791).** The two volumes are 0.48658855 and 0.54336907554 mm³. When projection lands on the opposite sheet, the face can use its own parameter curves after checking their lifts against the selected STEP curves.

#### Reading files, meshes and drawings

- **`quiddity manifest` now accepts and refuses the same files as the whole read, with two exceptions (For #810).** The streaming scan checks the header, each record's attribute count, value kinds and reference targets against step-io 0.4.0's own reader tables, extracted by `tools/step_reader_table.py`. An exhaustive test proves this against `step_io::read`, and a second test proves it against the whole read. The scan's limits are the whole read's limits, except one: an assembly whose placed instances total more than 500,000 faces is still listed, because a selected read of a product within the limit still works; the whole read refuses it. It refuses the malformed records the whole read drops, such as a vertex pointing at a direction or a string in a shell's face list, where it used to list a product, sometimes with the wrong face count. A valid file with no products, or only PMI or wireframe shapes, gets an empty manifest, where the whole read refuses it. The scan is also faster.
- **The whole read (`quiddity parts`, `read_part_definitions`) changes on some malformed and unusual files (For #810).** None of the 999 test and corpus files changes.
  - **It now refuses, naming the record:**
    - a dangling assembly link, which it used to drop silently;
    - a face written as a complex record that isn't the standard ADVANCED_FACE or FACE_SURFACE mapping, which it used to drop silently, giving 9 faces of 10;
    - a bare FACE in a shell, which was also dropped silently;
    - a cavity behind more than 8 nested oriented shells, which it used to drop silently;
    - a malformed REFERENCE or ANCHOR entry, naming its line;
    - a product structure that refers back to itself.
  - **It now reads:**
    - faces written as the standard complex external mapping, which step-io's scene skipped;
    - surface models reached through a chain of shape-equivalence relationships;
    - oriented closed shells in a surface model, whose faces it used to skip;
    - files whose integer-list or complex-face repair needs record ids of 2^63 or more, or a header with a missing `;`.
- **haecceity meshes a planar face with holes also when its plane's stored origin is far away (For #858).** With the origin far away, rounding could make a hole look like the outer outline, and the face was refused, depending also on the order of its loops. The same face now meshes the same way with the origin up to 1,000 km away in our tests. From #859 (@xu9299).
- **haecceity: hidden-line drawings no longer show a cracked face's outline as visible where it lies just behind another visible line (#745).** Where a file leaves cracks between faces, a face's outline could be judged visible although another face covers it, doubling a line. Such a stretch is now drawn as hidden where a nearer visible line runs along it within 1e-5 of the part's size (at most 0.02 mm) and a ray from the face meets another face. Nothing is newly hidden more than 0.02 mm from a line still drawn on our 947 test files; 39 files change. Where the two lines are not parallel, as beside a curved outline, the nearer line has to stay within that distance for at least 14 times it; 6 more files change, all hidden stretches checked against OpenCascade.

### Known

**Known losses against 0.7.3.** 0.7.3 gave these; now there is no answer, or a feature is missing or read differently.

- **Spline faces beside a very narrow knot span (#862).** 41 faces in the 1,000 supplier models have no area, and their solids no volume: such a span can hide something from the walk round the face's edges. The part keeps its frame and its features, unless a face has no area for another reason (see the line on a part's own frame). The frame's origin is then as good as 0.7.3's: it can be slightly off, and is not a measured centre of mass. Recognising such a part takes longer, and an integration budget limits that work without reporting it.
- **Pockets in solids with a spline surface that closes on itself (#861),** such as a round bar held as one surface: near its curved faces a volume probe is refused, and a pocket can be missed. See the entry on probes without proof.
- **A chamfer's `corner` in a file with several solids** can be missing beside a curved face, for example where one of the solids is not sewn. The chamfer itself is found.
- **Closed spline faces with a seam (#863):** faces with uneven knots whose outline as a whole lies off the side of the surface, even by 1e-10 of a turn, or is cut open through the middle of it, or has a rim written as a spline curve a whole turn outside; faces whose two seam curves are the same or too far apart; and faces with a tip open by about a thousandth of the rim or more.
- **Small and narrow spline faces far from the origin (#878):** from about five metres out a few can be refused, mostly ones whose edges are long for their area.
- **Very small spline faces,** a sliver in a rounding for example, can be left without an area (since #794). The solid then has no volume, and the part may have no frame of its own. 0.7.3 gave them. Seen on one of brep-bench's solids, on a face of 0.0007 mm².
- **Solids that don't quite close:** thin sheets with an edge that strays more than half the way to the other side, and thin or slit solids whose rims or corners are off by about 0.01 to 0.2 mm, because closing the gaps takes more than 1/500 of the surface. Of six known ones, three had a right volume in 0.7.3. A complete solid with very many tiny cracks can be refused too. Of 6,864 made-up thin parts, 1,023 lose a right volume and 990 a right area. Of 709 other made-up thin walls, built to be difficult, 34 lose a right volume (to 0.2%), and 73 wrong ones are now refused. See the entry on solids whose faces don't close.
- **Thin and folded spline faces (#815):** some closed skins whose seam is open by 1e-7 to 1e-3 mm, some sheets with a large slanted fold or several folds, and very lopsided hairpins. A refused face takes its solid's volume with it. See the entries on folded faces.
- **Spline faces where the search for a point on the surface gets stuck (#815, #825):** at a fold, and also at a corner of the surface where two sides run on in one straight line, though the face is sound there. The face has no area and its solid no volume, and the part may have no frame of its own. 0.7.3 gave them, but at folds they were often wrong: on brep-bench's solids by up to 49%.
- **Spline faces with unevenly spaced knots where two edges don't quite meet (#806),** even within the file's own uncertainty. The face can have no area and its solid no volume. 0.7.3 gave them. The part then has no frame of its own (see the next line).
- **A part gets no frame of its own where one of its spline faces has no area, unless every face without an area has a very narrow knot span (#907).** It is then recognised as it lies in the file, so features can be missed or depend on how the part is placed, and `evidence --framed` refuses it. This happens, for example, where the edges of a face with unevenly spaced knots don't quite meet at a corner, or where the face is folded or crumpled inside. 0.7.3 gave many of our made-up parts of this kind a frame, usually a right one; on some folded faces it was well off. We know of this loss only on made-up parts (#918).
- **Points beside a pole or a tip of a spline surface (#931):** within some thousandths of a millimetre of the skin they can be given the wrong side. A very thin skin that runs to a point (below about 0.03 to 0.05 mm on a 20 mm part) can read as empty. 0.7.3 had these right.
- **On brep-bench (53325bee)** 12 of 2,425 solids lose their volume: nine balls screwed round a tight helix, a bull-nose cut along a looping spline, a difference of two tumbling tori and a sphere sealed at its opening. In 0.7.3 three of them were right (one ball, the bull-nose and the tori), eight balls were wrong, by 0.002% to 6%, and the sealed sphere's faces don't close, so it has no true volume. 69 other solids have a volume and an area for the first time, and all of those match the bench's reference values.
- **A rounded corner where two other solids of the same file overlap (#782):** the rounding is reported as a cylinder face and not as a fillet.
- **A chamfer whose edge runs up to about 4 degrees off an axis, in a file with several solids,** may not be reported at all. It can be given a leg that is too long, as in 0.7.3, and the corner worked out from that leg then falls into material.
- **Flat faces whose holes just touch:** if the coordinates are rounded to 4 or 5 decimals but the file declares an uncertainty of 1e-7, the holes can count as overlapping. The face then has no area and its solid no volume.
- **Step levels that end exactly 0.5 mm short of the part's edge** are now read as risers, and a small face that shared such a level can lose its reading.
- **Some malformed files** are now refused as a whole; 0.7.3 read them and dropped the bad record silently. See Reading files, meshes and drawings.
- **`Part::arc` along a face's own seam (#837)** is always `Unknown` when either face lies on a B-spline or offset surface. 0.7.3 read many of these right with the faces in one order.

**Known faults.**

- **haecceity: some made-up closed skins get a wrong area where 0.7.3 gave none (#884).** 45 of the 75,403 made-up faces: 25 come out at exactly twice their area, three lose nearly all of it, and the others are off by 0.005% to 87%. No real part with this is known.
- **haecceity: the area of a very thin or nearly closed free-form face can depend on how the part lies, and can then be wrong,** less often than in 0.7.3. The numbers are in the entry on thin folded spline faces (#815).
- **haecceity: measuring a spline face can go on without end (#873),** as in 0.7.3. Seen on one made-up closed skin with a notch in its rim, moved and turned. A program can set its own limit on the work, `integration_budget`; without one there is none.
- **haecceity: the side of a very thin closed blade can come out two or three times too large, sometimes with a wrong volume too, as in 0.7.3 (#923, #916).** Three times: seen on made-up blades 100 mm wide and up to 0.15 mm thick, with six or ten edges to a rim; at 0.2 mm the same rims are right. The flat ends can be too large as well, with other numbers of edges too. Twice: seen on a blade 0.1 mm thick with exact rims.
- **haecceity: points inside a very thin closed spline skin can be called outside, as in 0.7.3.** Seen on 28 of 709 made-up walls, built to be difficult.
- **haecceity: closed blades whose rims lie a little off the surface can get a wrong area, as in 0.7.3 (#916),** and not only thin ones: 415 of 5,392 made-up blades do, 109 of them 0.5 or 2 mm thick with a rim only 0.01 to 0.045 mm off. The area can be far too small, even almost zero. All but one of the solids get no volume.
- **haecceity: the area of a very tightly bent sheet whose edges lie further off the surface than the bend's radius can be more than ten per cent wrong (#898),** as in 0.7.3.
- **haecceity: a face on a spline surface that closes on itself in v, running all the way round (#858, #853, #924).** With two rims and no seam edge it has no area, and its solid no volume. With its seam edge away from the surface's own seam, every point of the surface counts as on the face: points can be classed as inside or outside wrongly, rays can meet a wall that isn't there, distances can be too short, and a part's box too long. On a piece of a ring whose own seam lies inside the piece, points can be wrong whichever way u and v run. All as in 0.7.3.
- **haecceity: a ring face written without seam edges, with only a notch as its outline, has inside and outside swapped (#906),** as in 0.7.3: the notch counts as the face and the rest doesn't. Points in the ring are then called outside. The solid has no volume. Seen on a made-up ring.
- **haecceity: beside a sharp crease, an edge that strays a little from the surface can be followed on the wrong side (#867),** and the area is then wrong, as in 0.7.3. Of 48 made-up creased sheets 23 come out up to 62% too small, with the same numbers as in 0.7.3, which has 24 wrong. Thin skins that 0.7.3 got wrong only because of where they lie are cured in our tests.
- **haecceity: a sheet with two narrow ridges that cross can lose the ridges' area.** The straight edges of such sheets don't follow the ridges. 240 of 1,440 made-up cases are wrong, by up to 7%, and the others are refused; 0.7.3 had 1,435 wrong, by up to 15%.
- **A chamfer whose edge runs up to about 4 degrees off an axis can be given a leg that is too long,** as in 0.7.3, where its face can't be measured along itself, for example because it has a hole in it. The longer the edge, the larger the error.
- **haecceity: beside an open shell, in a part with a second solid, `volume::fills_at_most` can read a space as empty though it isn't (#927),** slightly more often than in 0.7.3: 180 of 18,487 made-up probes, 167 in 0.7.3.
- **haecceity: `volume::common_volume` still refuses 56 of the #779 checks, and a chip between 1e-6 and 2e-6 deep can read 0 (#779).** The refusals are made-up crosses of B-spline barrels, a pin inside a cylindrical probe, crossed cylinders meeting a sphere and two elbows; the code before this change gives a wrong number on each or refuses. A chip just over the documented 1e-6 coordinate floor reads 0 in 46 made-up cases, as in 0.7.3. No real part is known to meet either.
- On a B-spline patch of degree two or higher with uneven knot spacing, a spatial trim can still give a wrong area if the inverse chart cannot be verified and no isolated band is detected (#764).
- **haecceity: a wrong `volume::common_volume` or `fills_at_most` where a sampling line runs exactly along edges on both sides of the region asked about may remain for curved solids (#760).** For closed solids with only flat faces it is corrected.

## 0.7.3 (2026-12-16)

The code of 0.7.3-rc.2 plus two cost fixes (#740, #743). Those two follow; the rc.2 and rc.1
entries below cover the rest since 0.7.2. No public Rust or Python API is removed or changed
incompatibly. Additions since 0.7.2 include haecceity's `mesh::open_edges`,
`Part::solid_void_misplaced`, `NurbsSurface::control_bounds_over` and `RayCaster::clean_hits`;
quiddity's `recognition::DISCOVERY_REFUSAL_TYPES` becomes public, and `GeometryGraph` and
`BlendGraph` can now be shared between threads (`Sync`).

**Output changes since rc.2.** None: `quiddity FILE` and `evidence` are byte-identical on 947
corpus and fixture files apart from the version number.

**Against 0.7.2, measured directly.** Of 926 readable corpus and fixture files, 62 read `changed`
when a result saved by 0.7.2 is matched against 0.7.3's; three of those read `changed` against
themselves too, so 59 come from the upgrade, 13 of them corpus files (cgb202, cgb203, cgb207,
cgb217, cgb242, cgb243, gantry-plate, KTH T1, MFCAD++ 464 and 10127, NIST CTC-05 rd and AP242,
linkrods). Most features carry over; a few change family, merge or lose their match, so check
stored feature references when recognising stored parts again. The volume of cgb241 moves by
40.3 mm³ (4.4e-5 of it). Full recognition takes 2.7–14.0% fewer instructions on
cgb202, cgb203, cgb217, cgb242, cgb243 and NIST CTC-02.

### Fixed

- **Looking for polygonal bosses uses far less memory on parts with many solids (#740).** Each solid built its own copy of tables sized for the whole part; one copy is now shared. On 512 separate cubes the process peak falls from 196 to 36 MiB. Results are unchanged.
- **Looking for polygonal bosses no longer repeats the part-wide search for rounded edges for every solid (#743).** The search now runs once and each solid picks out its own. On 128 rounded blocks, reading the part and finding bosses takes 79% fewer instructions. Results are unchanged.

## 0.7.3-rc.2 (2026-12-15)

The second release candidate for 0.7.3, for testing. Changes from 0.7.3-rc.1 follow. No public
Rust or Python API is removed or changed incompatibly: `recognition::DISCOVERY_REFUSAL_TYPES`
becomes public.

### Added

- **`recognition::DISCOVERY_REFUSAL_TYPES` is now public (#733).** Lists the discovery-refusal families carried in `Features::discovery_refusals` and their record types, beside `recognition::RECORD_TYPES`, so downstream document readers can test that they handle every family a recognition document may publish. Additive only: no published document, family name, record type or order changes.

### Fixed

- **haecceity: a sphere face no longer loses the triangles beside its seam (#735).** A cap's seam to its pole is two sides of the face's boundary on one line. The mesher (`mesh.rs`) took such a line for one side, and could leave out triangles beside it. 0.7.2 and 0.7.3-rc.1 have the error too. At the default deflection, one sphere face of brep-conformance's `stacked-boxes-73bf…` was 31% short of its area (now 0.08%), and specify-core's `mesh_spherical_cap` was 1.2% short with 8 open sides (now 0.36%, closed). That cap meshes to 0.1 and 0.05 mm again, which 0.7.3-rc.1 did not reach. A B-spline face whose boundary doubles back on itself changes too: cgb217's face 29 has fewer open sides, and `bspline_crease_coincident`, a fixture made with a crease, is nearer its area at 0.01 × diagonal with more folds (964 to 1,263) and open sides (2,648 to 3,345), is accepted at 0.0015 and 0.003 and refused at 0.02. Those four are all that change in a 5,589-file scan at the default deflection and 0.01 × diagonal. New fixture `mesh_spherical_cap.step`.
- **Hole patterns are found within each solid (#737).** Equal holes were pooled across every solid in the file, so two plates side by side lost their grids when the gap between them did not fit the pitch: two plates, each with a 4 × 8 grid of holes, set 5 mm apart gave eight rows of 8 and no grid, and now give two grids. A row, grid or bolt circle whose holes are shared out over several solids is no longer reported as one pattern. Two identical solids in one place each keep their own patterns, although slots, pockets, oriented slots and gusset ribs give none there: `gantry-plate.step`, the same plate twice, goes from no patterns to three per plate, and one of its two loose hole sets goes, because the patterns claim those holes.
- **Skip disconnected circular face pattern trials (#704).** Each sector needs at least two connected faces. A disc whose cylindrical walls meet only its two caps now skips all pitch trials. Larger solids use the same connectivity condition before testing exact self-matches. The angular fit, area tolerances and 300-face limit are unchanged.
- **A tilted recess or passage far from zero is lost less often (#741).** This affects a part that recognition could not first move into its own frame, and callers of the lower-level functions. A record's frame is written to three decimals for its origin and six for its run, and the two checks on it allowed different amounts for that rounding: one grew with the distance from zero, the other stayed at 8e-4 mm. Both now allow 0.000868 mm plus 1e-6 of the distance. On the reported part, moved in 40 random directions at each distance, the recess is found 20 times instead of 11 at 3 m, and 7 instead of 0 at 11 m. A separate fixed limit of 0.002 mm still loses the rest.
- **haecceity: mass no longer integrates where the result is multiplied by zero (#742).** A boundary node that does not move across its inner integral's line adds nothing to a face's area, volume or inertia, and the inner integral is now skipped there. Every face, solid and part result on the corpus and fixtures is unchanged. With an integration budget set, some faces that were refused before are now measured. On cgb202, cgb203, cgb217, cgb242, cgb243 and NIST CTC-02, full recognition costs 10–20% less and reading the file and measuring every face, solid and the part 8–25% less (instructions, one thread).

### Changed

- **serde moves from 1.0.229, which is yanked, to 1.0.230 in the lock file (#751).** 0.7.3-rc.1's lock file has the yanked version.

### Known

- haecceity: a converged face with just under 2% of its mesh folded is accepted, though its area can be as far over: `bspline_crease_coincident`, a fixture made with a crease, is accepted 1.9% over at 0.003 × diagonal, where it was refused before #735. `folded_dropped` reports the folds (#747).
- **haecceity: some sphere caps that are tilted or have holes keep 2 open sides in their mesh (#748).** An edge passes the pole there and the triangles leave a small gap, so the part's mesh is not closed. `stacked-boxes-73bf…` also keeps 2 open sides.
- **A face's area stops where its surface ends, even if an edge runs slightly past it (#729).** On cgb242 face 517 and cgb243 face 543, some edges run up to 3.0e-4 and 1.5e-3 mm past the side where the B-spline surface stops, within the files' stated tolerances of 0.01 and 0.02 mm. Continuing the surface to the edge would add 3.5e-4 mm² (1.4e-4 of the area) and 8.1e-4 mm² (1.5e-3). Quiddity agrees with a reference that stops at the surface to 1.4e-10 and 1.1e-8; each of those rests on one converged method. 0.7.3-rc.1's notes called this a shortfall beside a pole, which was wrong.
- **On five faces quiddity's area differs from OpenCascade's, and quiddity's is the one that follows the 3D edges (#731).** An independent integral over the 3D edges agrees with quiddity on all five; OpenCascade is 8.8e-6 to 2.9e-3 away. On four (cgb202 face 1519, cgb217 face 96, cgb242 faces 356 and 510) OpenCascade follows the file's pcurve, which strays from the edge. On the fifth, cgb243 face 237, it falls between the two readings, and the reason is not known. The same check agrees on control-knob faces 15, 18, 19, 22 and 23 and impeller faces 20 and 22. Not checked, where the two differ by at most 5.4e-7: twisted-impeller, string_post face 0, gramil-assembly face 7, GRM-01_shank face 7, and fixtures 9d0b and cb3f.
- **haecceity: an edge's distance from a B-spline face with a pole can read far too large, which changes some drawings (#753).** `Part::edge_deviation` does this on 105 face-edge pairs in 21 of the 926 STEP files read, among them cgb202, cgb207, cgb217, cgb242 and cgb243; 0.7.2 does too. Recognition does not change on any of the 21 files when the distances are corrected. Hidden-line drawings do: on cgb242 the front view would show 30.4 mm more visible line (of 2,060 mm) and the back view 21.9 mm more (of 2,029 mm). Those corrected drawings have not been checked against an independent hidden-line result.
- **The mesh of cgb243 face 543 follows the file's trim, not the measured face (#729).** Its mesh area is 0.4835 mm² against a measured 0.5436 mm². 0.7.3-rc.1's entry gave the measured area as 0.5444 mm², which is the area if the surface is continued to the edges.
- **haecceity: some hidden line on cgb202's front view is drawn as visible (#745).** Draftwright counted 212 visible pieces from `hlr::project` on 0.7.3-rc.1 against 34 on 0.7.2: about 12.9 mm of hidden line shows as pieces of 0.03 to 0.09 mm. The cause is not traced.
- **Some recognition results are chosen between exact ties by rounding (#734).** Two candidates that are equal in geometry are compared exactly, so a change in the last digit of an area or location can change which one wins between versions. From 0.7.2 to 0.7.3-rc.1 this turned cgb203's frame by 51°, changed the frame of `countersink_split_by_slot` and of a segmented spring, and swapped two hole patterns on NIST FTC-10. One build always gives the same result.
- **Sliver B-spline faces read 2e-7 low (#728).** On `threaded_connector_109`, 28 sliver faces of 3.3e-8 mm² are each 2.06e-7 relative low. The part's totals are unaffected at 1e-9. The change tried for it was left out, because it moves cgb207 face 113 further from its reference.

## 0.7.3-rc.1 (2026-12-14)

The first release candidate for 0.7.3, for testing. Changes from 0.7.2 follow. No public Rust or
Python API is removed or changed incompatibly: haecceity gains `mesh::open_edges`. Fingerprints
stored by 0.5.5 for parts with an internal void or closed cavity may read Changed once, because
their void and body volumes are now more accurate (#670); in the test set these are cgb203,
cgb217, KTH T1, NIST CTC-05 (rd and AP242) and linkrods. Fingerprints of parts whose file gives
an edge a pcurve that strays from its 3D curve may also read Changed once, because those faces'
areas are corrected (#726, #730); every other face reads exactly as before.

### Added

- **haecceity: a part mesh's open edges are counted (#655).** New `haecceity::mesh::open_edges(&meshes)` takes `Part::mesh`'s result and gives, per face, how many of its triangle sides lie on a mesh edge that the part's triangles do not use exactly twice (a gap, or an edge three or more triangles share), with edge points matched across faces as `FaceMesh::boundary` gives them; a refused face counts 0 and its neighbours count the sides they share with it. The mesh is closed when every face meshes and the counts sum to zero. It is a separate function, not a `FaceMesh` field, so a face meshed alone (`Part::triangulate`) still equals that face in `Part::mesh`, and `Part::mesh` costs nothing more; one call is linear in the sides (0.3–0.6% of reading and meshing NIST ctc_02 and ftc_07). `Part::mesh`'s doc said summing `folded_dropped` told whether the mesh was closed; it did not (118 files open with nothing refused, folded or unconverged), and it now points to `open_edges`. On 5,547 corpus, fixture and brep-conformance 3.0.1 files the counts match the mesh-fault scan's open column face for face (81,755 in all). Additive only: no type, binding or output changes; the mesh is haecceity's Rust API alone (the quiddity crate, CLI and Python wheel do not expose it, and this repository has no WASM binding). `quiddity FILE` and `evidence` are unchanged.

### Fixed

- **Face areas are no longer read from a pcurve that strays from its edge (#726, #730).** A STEP file gives each edge a master pcurve on one of its two faces. Where that pcurve strays from the edge's 3D curve beyond the face's tolerance, recognition (and public `face_mass`, always) integrated the face on it, even where the 3D edges lie on the face and bound it exactly. Such a face is now measured, in both recognition and public mass, on its 3D edges where they all lie on its surface; otherwise, where the stray pcurve belongs to a neighbour, on the face's own pcurve if that agrees with it, else on its 3D edges; a stray pcurve of the face's own with edges off the surface is read as before. Faces whose file gives no stray pcurve read exactly as before, and only stray faces' public per-face areas change. The largest corrections, against OpenCascade or converged two-method references: cgb242 face 65 (24.5% low), cgb243 face 543 (11.5% low), cgb207 face 109 (10.9% low), cgb243 face 376 (10.2% low), cgb243 face 490 (8.6% high), cgb242 face 440 (7.1% low), cgb207 face 137 (6.4% high), cgb207 face 80 (2.16% high: 2.0929 now 2.0486515632 mm²), cgb243 face 381 (1.8% low: a geodesic triangle, now 6.399724166762 mm²) and threaded_connector_109 faces 143 and 3 (5.58e-3 and 5.55e-4 low). Solid volumes and areas move with them, and fingerprints stored by earlier versions may read `changed` on those parts. On cgb217 a boss becomes a turned step: `quiddity FILE` now agrees with `quiddity evidence`. A plane face whose own master pcurve bows from a straight edge on the plane beyond the file's tolerance is now measured on that edge. The mesher's boundary is unchanged.
- **haecceity: a boundary point within round-off of a corner of a B-spline face's domain no longer loses its velocity (#667).** Where a face's edges have no pcurves, each boundary node is inverted onto the surface, and a parameter within 1e-12 of the domain was snapped onto its side. A node on one side within 1e-12 of a corner was snapped onto both sides, held in both parameters, and given zero velocity, so the boundary integral dropped the strip between the corner and the node. On `ratw_30` (a 30° near-coincident rational crease with weights over 0.01–100, whose integrand is 240 and 660 at the side's two corners) the face's area was 4.0e-10 low against a converged reference; it is now 1.6e-12 low (`rat_5`, `rat_30` and `ratw_5` are unchanged at +3.2e-12, −3.9e-12 and −9.1e-13). Now only the parameter nearer its side is snapped, and the other is refined along that side. The issue's first trace, to the edge's curve interval, was wrong: `edge_interval` gives [0, 1] there to 1e-17. Diffing `quiddity FILE` and `evidence` between main and this change on the pinned corpus and every in-repo STEP file changes 22 files, all numerically. Outside the new fixture no length moves by more than 6.6e-12 of its part's size (`nist_ftc_07_asme1_rd` plate positions near zero, 4e-9 mm on a 626 mm part), and no face area by more than 3.1e-12 relative except two small faces of `threaded_connector_109` in `quiddity FILE`'s output: a 3.3e-8 mm² sliver, by +9.8e-11, and a 6.3e-4 mm² face, by −3.6e-11 (by haecceity's own face numbering every face of that part moves by at most 5.1e-12). A new fixture, `bspline_crease_rational.step.gz`, has the converged reference.

- **A solid whose faces' copies of an edge lie apart is measured as the closed shell they bound (#670).** Each face integrates its own copy of a shared edge (its pcurve, or the edge projected onto it), and where two faces' copies lie apart the shell is open by the ribbon between them: its volume, centroid and inertia then depend on the point they are taken about (the vertices' mean for `solid_mass`, the centroid for `volume_centroid` and `solid_inertia`), and so on where the part lies. On brep-conformance's crossing-cylinder slivers the copies lie 1e-11 mm apart and the volumes read 1e-7 to 2e-6 off their exact lens; on cgb241 and NIST ctc_02 they lie 0.03–0.04 mm apart and the shells' area vectors, zero when closed, were 3.4 and 2.6 mm². Each face's copy is now closed to the edge's 3D curve by a ruled strip (10-point Gauss along it, 3 across), kept as its moments about the edge's start so that its flux about any point is exact; each strip is signed outward by the loops' readings and the faces' area vectors against their rims about the shell's middle, and the strips' flux is added to the mass, centroid and inertia sums. An edge whose two copies cannot both be rebuilt stays open and the others close. A shell is not closed (its value is as before) where an edge is not used exactly twice, a loop's reading is ambiguous, the faces disagree on the way, or the strips do not close it: its area vector must at least halve, or end within 1e-11 of its area or within the round-off the strips' world coordinates leave in it (varying_pitch_sweep's open pcurve wires, and the tangent-to-axis revolves whose copies beside the pole are not rebuilt as the walk took them, keep their values). Strips within 8 ε of their coordinates are dropped. On the 102 crossing-cylinder slivers with an exact two-cylinder reference, 94 now answer within 1e-9 (none did); the other 8 are rod-nodes files whose geometry the reference does not model. At (−40, 25, 7), (1000, −500, 300) and (−3000, 2000, −1500) no shell's closure changes; the 14 slivers' inertia volumes stay within 4.2e-8 of their exact lens (main: 1.4e-6, within 5.8e-9 up to 1.1 m out) and `solid_mass` within 6.1e-7 (main: 1.4e-6), the float64 floor of a µm-deep lens 3.6 m out; cgb217's volumes hold to 5e-14. Of 13,850 corpus, NIST, fixture and brep-conformance 2.0.1, 3.0.0 and 3.0.1 files, 1,033 change by more than 1e-12, each with a shell the strips close: its area vector falls by a median 4.7e4, and its `solid_mass` and inertia volumes, taken about different points, agree to 1e-9 to 1e-12 where they were 1e-5 to 1e-7 apart (cgb241 4.8e-5 to 3.5e-9, ctc_02 4.4e-7 to 1.2e-11). The largest changes: cgb241 1.5e-4, cgb203, cgb207, cgb243 5e-5, the truck shaft fixture 3.3e-5 (46140.658 to 46139.134 mm³, design 46139.110; its centroid 35 times nearer the shaft's axis), NIST ctc_02 2.8e-5. Five test pins held open-shell values and now hold the closed ones (the truck shaft's two, NIST stc_10's volume and centroid, the parabola-cut cone now at its exact integral where OCCT's open-shell value was 1.2e-10 off, and the thin sphere lens and cap with a rim moved 1e-6, whose centroid now stays: the lens is nil thick at its rim). `quiddity FILE` changes on 507 of the 951 pinned corpus and fixture files, every one through the frame origin (the volume centroid; median move 2.7e-13 mm, at most 0.015 mm on cgb241): coordinates relative to it, hole-pattern numbering on ten NIST and Specify files, and three fillet records (317–319) on cgb202, and the frame gauge on cgb203, cgb245 and one fixture, whose centroids now lie on their symmetry axes (3.8e-4 mm off on main) so the gauge reads `orthogonal`. The moved origin also tipped a semicircle's sampling on NIST ctc_03 (32 segments or 33, by the ceiling of a half turn's round-off) and with it the flat pattern's triangulation under translation; a whole number of initial segments is now that number however round-off falls, which changes only ctc_03's and bendfm-4's flat-pattern triangulations (bendfm-4's vertices by up to 7e-4 relative) and face centroids elsewhere by at most 2e-9. Because void and body volumes are now more accurate, fingerprints stored by 0.5.5 for six corpus parts (cgb203, cgb217, kth T1, NIST ctc_05 rd and ap242, and linkrods) read `changed` once against this version, by a size; re-check those answers once. cgb203's frame also turns from one of its tied tiny-cylinder axes to another. Reading and measuring costs 10.0% more instructions on cgb242 (121.21e9 to 133.31e9) and 6.9% more on cgb202 (285.15e9 to 304.90e9), counted with callgrind; peak memory 1–2% more.
- **haecceity: an edge running through a sphere's pole meshes without folded fins (#635, part).** An edge sample within a degree of a sphere's pole has no parameters on the sphere (its face routes the boundary along the pole's line), so an edge's plan skipped those samples and kept one chord across them from wherever thinning left its last point, a millimetre or more out (`mesh.rs`, `PartMesher::make_plan`). The sphere face filled the gap between that chord and the surface with fins standing on it, folded against the surface, and the mesh was open there. Where the edge runs through the pole (to the chord tolerance) and the window is wider than that tolerance, the samples just outside the window are now kept, so the chord into the pole is the window's width; an edge passing beside a pole, a horn torus's apex and a sphere only a few deflections across are left as they were (kept there, the samples refused or folded faces that had meshed clean). Over 5,588 files (pinned corpus, in-repo STEP fixtures, brep-conformance 3.0.1) 11 of the 20 pole-fan faces of #635 now mesh clean (brep-conformance's sphere-pole-cuts, sectors-sharing-apex and post-on-a-ball cases; 420 faces in 300 files change, 19 of them better, none worse; folds 22,077 → 22,052, open sides 338,057 → 338,002); no face gains a fold, refusal, open side or unconverged mesh, and no mesh area moves more than 0.4% of the face's exact area. The other 9 (NIST ftc_07 and stc_07 faces 13 and 16, sphere-sphere-e716 face 1) fold inside the face, not on an edge's chord, and are unchanged. `quiddity FILE` and `evidence` are unchanged on the pinned corpus and the in-repo STEP files.
- **haecceity: a B-spline face folded over a third of its mesh is meshed right, and a converged face folded over a material share of it is refused (#717).** Two changes in `mesh.rs`. (1) An edge chord divided between two samples (a line edge sampled only at its ends) put its points at their fraction along the samples' parameter chord. On a B-spline whose parameter runs unevenly along the edge, that is not where they are: brep-conformance 3.0.1's `fixture-slab-top-still-row-733b` has a repeated control row (x = 20u²), its edge points sat up to 5 mm from their places, and a triangle in each of its top's 13 columns folded: 337 mm² left out, 740 mm² kept against an exact 402.49, and 33 open sides. On a freeform surface, where every point of such a chord lies on the surface at parameters inverted from its place, inside the chord's parameter box and in order along it, those parameters are now taken; a chord standing off the surface (an edge curving away between its samples, across a crease or a fold) keeps the parameter chord's places, as before. The slab meshes watertight at its exact area (20√405) and volume (2600). (2) The test that refuses a face whose triangles left out folded cover more than 2% of its meshed area (#671) ran only where refinement stopped short. It now also runs on a converged face's final mesh, after its folded edge chords are divided, as "its mesh folds back over a material share of it". It newly refuses cgb242 face 430 (a torus cusp, 5.3% folded) and `bspline_crease_coincident` (a crease folded 5° from itself, 3.3%); the slab, which it alone also refused, meshes after (1). On 5,587 corpus, fixture and brep-conformance 3.0.1 files (main → now): refused faces 33 → 35, folded faces 170 → 167, folded triangles 24,986 → 22,077, open sides 344,603 → 338,057, unconverged 50 → 50. No face folds more; the only faces with more open sides are cgb242 faces 45, 50 and 476, which share edges with the refused face 430. `bspline_crease_near` (unconverged) leaves out 8 folded triangles fewer and its area is 0.5% nearer exact. The other edge-chord folds of #635 (cgb202, cgb203, cgb207, cgb242, cgb243, bracket_positions) have a different cause, chords standing off the surface, and are unchanged. Mesh only: `quiddity FILE` and `evidence` are unchanged on the 943 pinned-corpus and in-repo STEP files. Meshing cgb242 and cgb202 costs 0.06–0.08% more instructions. New fixture `slab_top_still_row.step` (brep-conformance 3.0.1, unchanged).
- **haecceity: spline-fillet solids are measured at their 0.7.2 cost again (#713).** Since #650 every boundary node of a B-spline face with a kink looked for kinks beside it by rebuilding both knot-line lists, and since #658 each line it judged scanned the whole control net for its size; on brep-conformance's spline fillets that was most of the measurement, and seven files ran past 300 s. A face's knot lines, its net's size and each line's verdict are now read once per boundary loop. The same lines are judged in the same order, so every answer is unchanged (byte-identical on brep-conformance 3.0.1, the pinned corpus and the in-repo STEP files); `fillet-spline-walls-at-a-sharp-corner-19f5` takes 148e9 instructions, from 1,764e9 (145e9 before #650). #656's step in the bisect was code layout: with one codegen unit both sides retire the same instructions.
- **Obround slots on a pitch finer than 0.5 mm are each found (#708).** An obround record's ends took every cap within an absolute 0.5 mm across and along it, so on a finer pitch each slot also matched its neighbours' caps, saw competing caps at both ends and was dropped without a reason: two, three or twelve 0.3 mm slots on a 0.45 mm pitch gave 0 slots. The caps are now matched within the same tolerance as #700's merge, the smaller of 0.5 mm and half the record's width (`recess_obround.rs`, `recess_reduce.rs::width_merge_tol`); a neighbour's cap is at least a width away, and slots 1 mm or wider match as before. Generated obround combs (0.2 mm at 0.3 and 0.45 mm pitch, 0.3 mm at 0.32 and 0.45, 0.4 mm at 0.48) give every slot at its full length (10.2 to 10.4 mm), as the coarser combs did. `same_channel_line` and `corner_notch_proposals` keep the absolute 0.5 mm: collinear and staggered 0.2 mm slot lines on 0.35 and 0.45 mm pitches are counted right (the gap probe keeps neighbours apart), and a corner notch has no repeat to confuse. New fixture `fine_pitch_obround.step.gz` (`tools/make_split_slot_fixtures.py`).
- **A slot whose walls are split into coplanar faces is one slot of its full length (#709).** Slot, pocket and channel readings paired wall faces one by one, so a long wall split into two or three faces paired piece by piece: a comb's open-ended openings each gave two half-length slots (8 for 4), and a closed opening's half walls read as channels (16 for 4 openings) that displaced the slot, so none was found. Within a wall's coplanar region (`regions::coplanar_region`), the run of strips that span its extent across and abut it end to end now pair as one wall (`recess_core.rs::Scan::wall_of`), also where the region holds other faces, such as a groove's wall across the tooth between two collinear openings; a slot is defined by every piece. A split wall's pieces also gave the opening's passage section more than four vertices, so the passage counted as non-rectangular and superseded the slot; reconciliation now counts the section's corners (`reconcile.rs::corners`). A channel, and its open-channel section recess, read a split side wall as its pieces' union too: a full-length 4 mm groove whose walls are split is one 24 mm channel, as unsplit, where main gave two half-length pockets, and an open-ended slot or stepped opening with split walls keeps the channel and section recesses its unsplit twin has. A through slot under a flush pocket of its length, both with split walls, now gives the 2 x 10 mm slot and the 4 x 10 x 1 mm pocket beside the prismatic pockets main gave. A blind pocket whose walls and floor are both split is still not a `pockets` record (main and now: one prismatic pocket). Generated openings 2 mm and 0.2 mm wide, open and closed, with long walls split in two, in three, at unequal points on the two sides, and near the middle, and an obround slot with split walls each give one slot per opening at its full length; collinear slots end to end across a 1 mm or 0.2 mm tooth still count two per line, and two or three collinear 2 x 8 mm split openings joined by a groove across each tooth (at the top, at mid-depth, or along one side) give what their unsplit twins give, 2 or 3 slots of 8 mm (main: 4 to 6 of 4 mm). On mfcadpp_holdout 464 a 2 x 2 x 13.47 mm square pocket whose walls are split is now one pocket of that size, replacing two 0.89 and 1.11 mm-deep slab readings of its half walls (pockets 5 → 4; two readings of its other walls, which have an opening between their pieces, are unchanged). The full `quiddity FILE` and `evidence` output is otherwise unchanged on the 942 pinned-corpus and in-repo STEP files, but for the two new fixtures (0 slots on main, 4 each now). New fixture `split_wall_slots.step.gz` (`tools/make_split_slot_fixtures.py`). Not changed: `risers` still reads each piece of a split wall.
- **Rectangular slots on a pitch finer than 0.5 mm are each found, or refused with a reason (#700).** Slot and pocket readings merged when their centres lay within an absolute 0.5 mm, so a comb's openings at 64 (0.233 mm wide, 0.465 mm pitch) or 128 (0.117 mm, 0.233 mm) chained into one group, and the rule that a tolerance chain does not prove one occurrence dropped the whole group silently: 0 slots where 64 and 128 are right. The merge tolerance is now the smaller of 0.5 mm and half the narrower reading's width (`recess_reduce.rs`); disjoint recesses side by side have centres at least that width apart, so they never chain, and recesses 1 mm or wider merge as before. The issue's four combs give 16, 32, 64 and 128 slots (and one slot pattern each); generated combs of 48 and 96 openings, unequal widths (0.15/0.3/0.6 mm, 0.1 mm teeth) and 0.05 mm teeth give every opening. A slot group that still chains is published as `SlotRefusal {reason: "unresolved_colocated_readings", faces}` in the new optional discovery-refusal family `slot_refusals` (schema `/6` unchanged, no fingerprint) instead of disappearing. The full `quiddity FILE` and `evidence` output is unchanged on all 852 pinned-corpus and in-repo STEP files. New fixture `fine_pitch_comb.step.gz` (`tools/make_fine_comb_fixture.py`). The slot scan's cost on such combs (#700's timing) is unchanged. Obround slots on such a pitch are covered by #708.
- **Oriented-chamfer discovery on a many-sided face is fast again (#706).** Since #673 a single-loop planar face with four or more neighbours tries every pair of them as supports, and each pair re-read both supports' shared edge and normal, rebuilding the face's edge list (quadratic in its edges) each time: about N⁴ on a plain N-gon prism. Each neighbour's support edge is now read once before the pairs are tried; the pairs and their tests are unchanged. `oriented_chamfers::discover` alone, after every face's mass is asked, HAECCEITY_THREADS=1, instructions retired, median of 3 (v0.7.2, main, now): plate_127 0.051e9, 1.90e9, 0.038e9; plate_255 0.25e9, 21.4e9, 0.19e9; plate_511 1.64e9, 286e9, 1.16e9. The CLI on cgb242 and NIST ctc_02 costs the same as on main. `quiddity FILE` and `evidence` are unchanged on the pinned corpus and every in-repo STEP fixture (939 files) and on 706 generated chamfer sweeps and lookalikes (the #664/#672 roll sweeps and constructions).
- **haecceity: a spheroid face over half a turn meshes its own side of the poles, or is refused (#689).** In `mesh.rs`, a face on a surface of revolution of a whole ellipse (a B-spline closed in both u and v, its poles at a side of the v range and at an interior knot) had its loop unwrapped the short way round each pole. A 270° revolved spheroid meshed its 90° complement, 66.7% short and kept; 225°, 315° and 359° likewise (−40% to −99.7%). Each pole visit now turns the face's way (the loop's left seen from su × sv, as a sphere's poles are routed), a turn over half a turn runs along the pole line, a loop closing along a pole line does not count as running round u, and a normal on a pole line is taken just on the face's side of it (on the line it was noise, and triangles there were dropped as folded). Such a surface covers itself twice with opposite normals, so a loop inverted from its edges' points alone, with no usable parameter curves to name the sheet, is refused ("its surface covers itself twice …"); without parameter curves main meshed a 90° spheroid right only because the short way was the face's, and a 270° one as its complement. Revolved spheroids of 45° to 359° at r = 0.05, 0.5 and 500, at 0.001, 0.01 and 0.1 × diagonal, all mesh within −0.12% to −1.30% of their closed-form area (the angular deflection's shortfall at the coarsest); every one over half a turn is watertight with nothing folded, and those of half a turn or less fold no more than on main (most less). The same revolves cut as pockets from a block (reversed faces) mesh their own side too. Spheres and tori of every angle are unchanged. On the 5,547-file scan, at the default deflection and at 0.01 × diagonal, two files change: tangent-to-axis-561f's faces 2 and 5, refused on main (#646), now mesh, and with faces 0 and 1 closing the part is watertight (total area −0.15%, volume −0.46% of springrep's at 0.001); tangent-to-axis-f8e291's face 2 has 8 fewer triangles and its area moves 4e-7, with the same fold and open sides. `quiddity FILE` and `evidence` are unchanged on the pinned corpus and every in-repo STEP fixture (938 files). New fixture `spheroid_270` (build123d generator, README provenance).

- **haecceity: a small sphere's edge from its pole vertex is one chord in both its faces (#686).** In `mesh.rs`, a sphere face's side from a pole at the part's vertex to the next point of an edge ending there was not taken as that edge's chord. On a quarter or eighth ball of radius 0.5 at 0.001 × diagonal, the half-meridian edge's chord from the pole sags 1.35 µm at its middle against a 1.22 µm deflection; the edge's thinning judged its samples, at most 1.20 µm off. The sphere divided that side alone and the plane beside it kept the chord, leaving two open sides on the sphere and one on the plane at each such pole (two poles on the quarter ball, one on the eighth). The side is now that edge's chord for both faces: the parts mesh watertight, folding nothing, at 0.001, 0.01 and 0.1 × diagonal. On the 5,547-file scan eight sphere faces change at the default deflection (seven of them whole balls closed by a seam), each 0.0012–0.0016 points nearer its exact area, with no fold, open side or refusal added in that scan (a seamed cap it did not cover stopped meshing to a fine deviation: #735); none changes at 0.01 × diagonal. Not changed, as #686 records: cgb202's 150 open sides are sphere face 1740's sides on edge 1076, shared with B-spline face 399, which is refused at every deflection because its boundary crosses itself in parameter space (edges 1077 and 1078 leave vertex 700 tangentially, 1–15 µm apart over 2 mm, and their parameter images cross). Revolved half-spheroids lie on B-spline surfaces closed in both directions, with a pole line at an interior knot, which the mesher does not treat as poles (#646).

- **haecceity: sphere faces no longer mesh over their area at coarse deflections (#679, #684).** Two mesher causes, both in `mesh.rs`. (1) An edge chord across the window by a sphere's pole, where the sphere has no parameters, took as the edge's point there the face's first pole without a vertex within the deflection of the skipped samples. At a deflection larger than a small sphere's diameter the far pole qualified too, so the edge's point was put across the ball: a fin through the sphere face and the face beside it (cgb202 at 0.01 × diagonal: 168 sphere faces over their exact area, up to 253%; the cylinder beside NIST FTC 07's ball ends 124% over, with 176 mm² left out folded). The pole the skipped samples lie by is now taken. (2) A sphere's side along a parameter line (the meridian closing a hemisphere through its pole) was divided only when it sagged more than the deflection. At 0.01 × diagonal NIST STC 06's hemisphere (face 33) kept its 3.7 mm-sag quarter meridian as one chord, refinement crowded points against it, and each triangle there stood in the meridian's plane over the arc's segment, on both seam sides: 8.6% over and refused by #671, and 7% over and kept at 0.05. Such a side is now also divided to the angular deflection, as an edge is. Face 33 meshes converged at every deflection from 0.001 to 0.1 × diagonal, −0.58% to −2.07% of its exact area (short only by its chords), and no cgb202 sphere face is over its exact area at any of them. At the default deflection no face of the 5,547-file scan changes; at 0.01 × diagonal 743 faces in eight files change, none gaining a fold, an open side or a refusal: refused 37→35, folded 9,389→8,079, open 85,893→83,305.
- **haecceity: tiny B-spline caps mesh, and caps and seams beside a collapsed side close (#643, #644, #645, #647).** Three mesher causes, each in `mesh.rs` alone. (1) On a B-spline surface closed in u, the rim samples of a tiny cap beside a side collapsed to a point (rims of radius 0.013 to 0.028 mm) were inverted to the domain's end, crawling along the seam towards the point, and stayed there, up to a rim radius off their samples, so the loop crossed itself and the cap was refused. A sample still off the surface is now inverted again from its neighbour's parameters along the loop. This fixes the 7 caps of #643 and #644 (lemons, spheroids and paraboloid tips); #643's stated cause, the pole endpoint's u, no longer occurs on main. (2) A cap closed along its collapsed side (#633) ended its closing run at `a + (b - a)`, which rounds a first u of 3.3e-31 to 0, so the polygon stepped back at the corner, inside out, and the cap meshed with a hole there (#647; also spheroids-114a's 13 open sides). The run now ends at the first u exactly. (3) Beside a collapsed side, refinement crowds points against a seam, each about 1e-8 off its line, in a fan from one seam point; the fan's last triangle, flat in parameter space and standing on edge, was left out as folded because one corner is an edge point (#635 keeps such triangles off the edges), cracking the mesh along the seam (#645). A triangle with a single boundary point has no side on an edge's chord and is now kept; one with two (an edge point and a pole at a vertex count both) is still left out. On 5,547 corpus, fixture and brep-conformance 3.0.1 files at the default deflection: refused faces 32 → 25, folded triangles 11,106 → 11,081, open mesh edges 81,755 → 81,025, unconverged 37 → 37; 38 faces change, none more folded, more open or newly refused, and the 7 new meshes are watertight within 0.16% of their exact areas. At 0.01 × diagonal: refused 44 → 37, folded 9,429 → 9,389, open 86,577 → 85,893, unconverged 81 → 81; 42 faces change, none more folded or more open; five sphere faces of cgb202 keep a 0.046 mm² fin (deflection 6.3 mm) that closes 3 open sides, 0.7% of their area. Not fixed: #646 (a surface closed both ways whose pole line lies at an interior knot needs pole routing and closure on such lines, a larger change) and one corner of tangent-to-axis-ce6f face 2 (2 folds and 3 open sides left, a genuine fold where a vertex on the pole is used at two places). Mesh only: `quiddity FILE` and `evidence` are unchanged.
- **A plane's mass no longer integrates its whole solid (#668).** Since #605 the side net decided an open face's verdict from its solid's polarity, which integrates every open face of the solid: asking a few planes' mass, as Draftwright's step levels do, cost as much as the solid's mass (bolt_thread_knurl 710,589 work units against 8,064 in 0.7.1). A plane never reaches a free side, so its verdict asks only whether the solid's open faces that take the other side are at least as many as those taking its own (`sense`). That count now stops once the remaining faces cannot change it, counting faces already integrated first and then planes; each face's side is cached. The verdict is the same; only the work changes. Asking every horizontal and vertical plane's mass (work units, main → now, 0.7.1): bolt_thread_knurl 710,589 → 146,784 (8,064), thumbwheel_thread_knurl 1,130,403 → 291,783 (13,440), mfcadpp 10163 1,578,612 → 210,480 (198,152), NIST ctc_02 6,984,464 → 3,847,056 (820,848), ftc_07 1,460,448 → 560,304 (355,488). A whole solid's mass takes the same work and instructions as before. Every face's mass and verdict and every solid's mass and refusal are unchanged, in two query orders, over the corpus, NIST, the fixtures and brep-conformance 2.0.1, 3.0.0 and 3.0.1 (12,927 readable files).
- **Two-sheet crescent revolves are measured exactly again (#677).** The #660/#666 change reads a pole step's side a sixteenth of the edge's distance from the pole, not of its parameter. On a crescent (one B-spline profile out to one pole on one arc and back on a second, touching the axis at its middle knot), that point lies half a millimetre from the pole, where the two sheets are 0.02 mm apart, and its unseeded inversion landed on the other sheet: the step was read the wrong way round, the walk measured the complement, and 46 closed crescents with the wider gap (180°–315°, clean and noisy), exact on 0.7.2, were refused. A foot point farther from its point than the pole touch (10× the pole precision) is now inverted again from its mirror image across each pole line inside the domain and from each knot span's middle, and the nearest kept. All 46 answer again with the values 0.7.2 gave (within 1.1e-9 at 1e-9 noise, 2.3e-15 without); 64 more crescents that #660 refused now answer, the 0.004-gap ones within 1.6e-12 without noise. In the reviews' 27,994 synthetic revolves nothing else changes class against #660/#666: no value it fixed reopens (the clustered-knot family stays 0 wrong, 242 exact). One newly answered 1° crescent with a 0.004 gap and 1e-9 noise reads 6.2e-6 off its noise-free closed form, as 0.7.2 did; such a sliver's volume is defined only to about 5e4 times the edge noise (three exact volume formulas disagree on it by 1.2e-5), its error is exactly linear in the noise, and it is 1.6e-12 without noise. On the corpus, every in-repo STEP fixture and brep-conformance 2.0.1, 3.0.0 and 3.0.1 (13,843 files) no value changes; `quiddity FILE` changes only on the new fixture and `evidence` is unchanged. The integration-work counter is unchanged on the corpus and cgb242.
- **haecceity: an unconverged face whose mesh folds over a material share of it is refused at any deflection (#671).** #638 refused a face only when the 60,000-vertex cap stopped its refinement more than 10 deflections off the surface, a bar that moves with the deflection. At 0.01 to 0.1 × the part's diagonal, brep-conformance's `sweep-heavily-twisted` faces (3.0.0 and 3.0.1) stopped nearer than that, or below the cap, and were kept with folds over 4–41% of them and their area 6–59% high or 29–90% low; at an angular deflection of 0.1 five more were kept 1.9–2.2% high at four of the five deflections. The cause is the surface, not the mesher: these B-spline tubes are crumpled (45d01's twisted face has an area of 2,413 inside a bounding box of diagonal 15, between end discs 1 across), and no mesh within the cap follows them at any of these deflections. A face whose refinement stops short is now refused, as "its refinement stalls with its mesh folded over a material share of it", when its triangles left out folded cover more than 2% of its meshed area, or those kept cover more than 1% beyond its exact area (integrated only for a face that did not converge); it is not meshed again with its edges' spatial samples. Neither test depends on the deflection. Unconverged faces without such folds keep their mesh, reported unconverged as before (the largest share at the default deflection is a rim fillet's 1.04%). Across those 16 files at deflections 0.001, 0.003, 0.01, 0.03 and 0.1 × diagonal and angular deflections 0.5, 0.3 and 0.1, every face is now refused or kept within 0.91% of its exact area with folds over at most 1.97% of it. On 5,547 corpus, fixture and brep-conformance 3.0.1 files no face's mesh changes at the default deflection; at 0.01 × diagonal 4 faces are refused that were kept: two twisted sweeps (folds over 7%, area 8.7% high) and face 33 of NIST stc_06 (both its copies), kept unconverged 8.6% above its exact area. Meshing a part whose faces all converge costs the same; a face that does not converge pays its area integration once (cached on the part). `quiddity FILE` and `evidence` are unchanged.
- **A tilted chamfer whose ends meet fillets is found, with its own legs (#673).** `oriented_chamfers` took only a bevel bounded by four straight edges with four neighbours, so a 3 mm chamfer on the top edge of a side turned in plan, with the vertical corner edges at its ends filleted, was reported by the axis-letter `chamfers` detector with box legs below about 4° (5.062 / 3.0 mm at 2°) and missed above. A planar bevel with one loop is now also taken when its two support edges are straight and every other edge lies beyond their common span; such a reading is dropped when a support is itself a smaller reported bevel (a land between two chamfer strips). Plain quadrilateral bevels are unchanged. In a 0.1° sweep from 0° to 30° (1,806 files: fillet radii 0.5, 1, 2 and 5 mm on a 3 mm chamfer, and 2 mm fillets on 0.5 and 10 mm chamfers) every chamfer is found once with its construction's legs and angle. On the corpus and every in-repo STEP fixture, `quiddity FILE` and `evidence` change only on cgb243 (six 0.5 mm edge breaks on inclined runs newly found, matching its 38 other 0.5 mm chamfers) and mfcadpp/10127 (one 0.173 mm chamfer newly found, on a face MFCAD++ labels chamfer).
- **Stacked lemons and spheres are measured exactly, or refused (#660, #666).** Three wrong values on B-spline revolves of profiles touching their axis at interior knots were accepted. Past such a touch (a pole inside the surface) a boundary node was inverted from the walk's last node on the pole's other side, landed on another meridian beside the axis 1e-4 away, and the nodes after it slid along the axis: two stacked lemons' area read up to 3e-7 off, even without noise, their volume exact (#666). A foot point that far off its point is now inverted again from the walk's last node mirrored across the pole line, and from a thousandth of the domain either side of it, and the nearest kept. A stack of four lemons or spheres read its complement: every quarter, half and three quarters of the side planes' edges fell where the profile touches the axis, where the plane's domain is pinched, so the revolve's loop was not corroborated (#660). Each neighbouring edge is now read where it lies far from the revolve's poles, chosen by geometry (at each 32nd of it and each knot span's quarters, kept where it lies at least a quarter as far from every pole as the farthest such point), not by parameter alone: a profile whose knot spans beside a pole cover 1e-6 radians puts every parameter fraction of those spans at the pinch (main read such a stack over 90° 1.6e-3 off). Such a profile also puts a boundary node just past the pinch beyond Newton's reach from every seed: a node still far off its point is now sought along the walk's own meridian by its distance alone, and kept only where it lies on the surface; and a pole step's side is read a sixteenth of the edge's distance from the pole, not of its parameter. An open shell's revolved face has no neighbours to corroborate its loop, and its steps at the poles were taken the short way, or its walk followed noise beside the poles (225° read as 135°, 90° as 270°): such a face now takes its steps the face's way where that is also the short way, and is refused where it is not. In the #599, #651 and #660 reviews' 22,066 synthetic revolves the 71 wrong values (14 closed stacks reading a complement, 15 open-shell faces reading 0.2 to 3 times their area, and 42 values 1e-11 to 3e-7 off, nearly all stacks) are exact or refused: 63 exact (within 8e-13 without noise, within the edge noise with it) and 8 open-shell faces refused, and 248 refused ones now answer (216 stacks of four), all exact. Five open-shell faces that answered right now refuse (four horns of 180.001° to 315° and a four-sphere stack of 225°, each wider than half a turn at its pole, which nothing checks). In the #660 review's 448 stacks with knot spans of 1e-4 and 1e-6 radians beside the poles (`lem2k`, 1° to 359.9°, noise 0 to 1e-8, closed and open) main read 53 wrong (complements and up to 2e-3 off); none is now wrong, 242 answer exactly and 206 are refused, 8 of them right on main (open-shell faces wider than half a turn); of 1,344 more of its horns, four-sphere and nine-span stacks, none is wrong and 9 open-shell faces wider than half a turn that main measured are refused. On brep-conformance 2.0.1, 3.0.0 and 3.0.1, the corpus, NIST and the fixtures (13,838 files) no value changes but the four new fixtures', and `quiddity FILE` and `evidence` change only for those four. Integration work on the corpus and cgb242 is unchanged.
- **A planar chamfer whose run is a few degrees off an axis is found, with its own legs (#664).** The axis-letter `chamfers` records took a bevel whose normal was within about 4° of square to an axis as running along it and measured its legs on its bounding box, and `oriented_chamfers` only took runs more than about 8° (cos 0.99) off every axis. A 3 mm chamfer on the top edge of a side turned 4.2° to 8.0° in plan was found by neither; one turned 0.1° to 4.0° was reported with box legs (5.097 / 3.0 mm at 2°, 7.203 / 3.0 at 4°). `oriented_chamfers` now takes every run that is not parallel to an axis (to 1e-6, the sine `chamfers` uses for a parallel run), and `chamfers` leaves a bevel that `oriented_chamfers` reports to it, so each is published once. **Working-family change:** a chamfer whose run is 0.1° to 4° off an axis is now found by `oriented_chamfers` instead of the axis-letter `chamfers` detector. Published records still merge `oriented_chamfers` into `chamfers`, so callers see it as `chamfers/N`, with corrected legs; its record index may change, and its `family:faces` id does not. Its `axis` is now the run's direction vector, as for every oriented chamfer, where it was an axis letter. In a 0.1° sweep from 0° to 30° (2,408 files: tilt in plan and in elevation, a compound tilt, the side's top and bottom edges, 0.5, 3 and 10 mm and 3 × 5 mm chamfers) every chamfer is now found once with its construction's legs and angle. On the corpus and every in-repo STEP fixture, `quiddity FILE` and `evidence` are unchanged.
- **Heavily twisted sweeps answer in seconds (#600).** brep-conformance 3.0.1's four largest `constructions/sweep-heavily-twisted` solids (8.6–18.7 MB) are one rational B-spline tube, closed round its profile with 1,388 knot spans along the sweep, bounded by its two rims and a seam walked out and back. The seam's foot points stray from the iso-line by about 1e-13 of the period, which the boundary integral read as motion across its inner integral's line: every seam node ran an inner integral across all 1,388 spans (2.1e9 to 9.8e9 integrand evaluations, 640 s to 3,800 s single-threaded, beyond the acceptance run's 300 s). An edge a face's loops walk both ways, whose loop samples all lie within 1e-9 of the period of a closed B-spline's seam line, now does not move in that parameter, as a held side does not (its two passes cancel exactly in any case). The smaller pair now take 4.3e7 work units and 16 s (area 1208.93473485816 against 1208.9347348578 to 1208.9347348586 from an independent tensor Gauss–Legendre integration; springrep's 1208.9347835 is 4.9e-5 high), the larger pair 8.6e7 and 34 s (2414.86760086145 against 2414.8676008614 to 2414.8676008620; springrep 2.8e-4 high). Volumes now agree with springrep to 2e-13 where main was up to 7e-12 off, and e08e of the same family, which main measured 2.5e-10 high, matches its siblings. On brep-conformance 2.0.1, 3.0.0 and 3.0.1, the corpus, NIST and the fixtures (13,832 files) no value moves by more than 1e-13 of its own scale and no answer is gained or lost besides these; NIST ctc_02, ftc_07 and cgb242 take the same work.
- **A face the vertex cap leaves far off its surface is refused, not meshed with folds (#638).** When the 60,000-vertex cap stops a face's refinement while its last round still finds the surface more than 10 deflections from the mesh, the face is now refused as "its refinement stalls far off the surface at this deflection", and not meshed again with its edges' spatial samples (that would not change it). More points do not help: with a 1,000,000-vertex cap the worst stays 7.7 deflections off. These faces were meshed folding over 7–50% of their area: the twisted-sweep faces of brep-conformance 3.0.1 `sweep-heavily-twisted` (46–257 deflections off; even 3 million vertices leave them 11–99 off). Faces the cap stops nearer, at most 5 deflections off in that set, keep their mesh, reported unconverged as before. On 5,547 corpus, fixture and brep-conformance 3.0.1 files only those 6 faces change: refused faces 26 → 32, folded triangles dropped 65,413 → 11,106, unconverged 43 → 37; every other face's mesh is identical (open mesh edges 159,920 → 81,755, as the refused faces' neighbours' sides now count as open). `quiddity FILE` and `evidence` are unchanged.
- **Mesh refinement stops at a round that inserts nothing (#638).** Beside a pole or a collapsed line, every point a face's refinement asks for can already be a vertex (the midpoint of an edge pinned there), so a round inserts nothing and each later one repeats it exactly up to the 40-round cap. Refinement now stops at such a round, reporting the face unconverged as before. Meshes are identical on 5,547 corpus, fixture and brep-conformance 3.0.1 files (every face's full mesh compared), and `quiddity FILE` and `evidence` are unchanged; the faces that reached this fixed point within 40 rounds skip their last 4–15 rounds.
- **Stacked lemons are measured the face's way round, and a noisy bow apple refused rather than 6e-6 off (#660, #659).** A revolve of two lemons stacked on the axis (one B-spline profile touching the axis at an angle at an interior knot) read its complement, accepted: at 225° the 45° one. Each side plane's two edges have their middles at that touch, where the plane's domain is pinched, and the probe there read the plane's loop backwards, so the revolve's loop was not corroborated (#651) and its steps along the poles went the short way. Corroboration now reads each neighbouring edge at a quarter, half and three quarters along it, and an edge tells only where its readings agree. A bow apple (one face over two 90° sectors, its loop reaching each pole twice, edges off by 1e-10) read its volume 6e-6 off: the edge leaving a pole was inverted from the previous edge's angle, more than a quarter turn away, and its first node fell on a wrong point. On a loop reaching a pole twice each step there now takes the next edge up on its own angle, on the turn nearest the walk (the face's side is still not assumed, and the loop's turns are still the walk's); that bow is now refused, since the walk's turns then put its two lunes on different turns and the side net sees the loop run against the face. In the #599 and #651 reviews' 17,678 synthetic revolves the 4 stacked-lemon cases that were wrong are exact (within 1e-10), the bow is refused, 308 refused ones now answer (78 stacked lemons and 230 stacked spheres, all within 5e-8 of their 40-digit closed forms, the edge noise), and none newly answers wrong or refuses. On brep-conformance 2.0.1, 3.0.0 and 3.0.1, the corpus, NIST and the fixtures (13,830 files) no value changes, and `quiddity FILE` and `evidence` change only for the two new fixtures. Integration work on the corpus and cgb242 is unchanged.
- **Revolves reaching their axis are measured the face's way round it, or refused (#651, #599).** A B-spline SURFACE_OF_REVOLUTION whose profile is tangent to the axis (a horn torus revolved part of a turn, edges and vertices off by 1e-12 to 1e-9) read one or two whole horn tori too much: its boundary points within ~1e-6 of the pole lie ~1e-13 off the axis, so their angles are noise, and the walk followed them to the nearest turn (a 1° horn read 133.42 for 0.18506). Beside a line of the surface that collapses to a point, a point whose parallel is too short to place it to a twentieth of a radian at the file's precision now keeps the walk's angle, and the loop's step along that line is taken with the face on its left (seen from the outward normal), not the short way: a face wider than half a turn at the pole was read as its complement. A line inside the domain that collapses (a profile touching the axis at a knot) is found like a side, and where it ends the face's domain serves as the inner integral's reference. Steps are taken so only where the loop's neighbours corroborate that the writer's loops run with the face's sense (truck writes its shaft ends' loops the other way), not for a loop of one edge or one coming to the same line twice (a bow of two lunes), and a loop that, so lifted, would wind round the pole is refused. brep-conformance 3.0.1 `tangent-to-axis-561faa1207cd6a22` (270°, touching the axis at an interior knot), refused before, now answers 2131.834550635301 and 1024.7673898409353, within 1e-15 of an independent 40-digit integration; its centroid and inertia match springrep to ~1e-15. In the review's 1,344 noisy horn revolves (1° to 359.9°, noise 1e-12 to 1e-9, six seeds), main read 14 wrong and answered 516; now none is wrong and 1,124 answer (220 still refused, all refused on main too, nearly all between 179° and 225°). In the #599 review's 13,700 synthetic revolves none newly answers wrong or refuses, 2,346 refused ones now answer and 14 wrong ones are right. On brep-conformance 2.0.1, 3.0.0 and 3.0.1, the corpus, NIST and the fixtures (13,808 files) 10 differ: 561f answers, four lemons move by up to 5e-13 (closer to springrep, but the half lemon 4e-13 from its closed form, 1.5e-14 before), and five other tangent-to-axis faces by round-off. `quiddity FILE` changes only for the `half_lemon.step` fixture (its face area and frame scale by 3e-13); `evidence` is unchanged. Integration work on the corpus and cgb242 is unchanged.
- **A narrow feature of a B-spline face between its sample points is measured, and a void crossing it refused (#622).** A 40 mm box whose top face is a 60 × 60 bicubic B-spline with a pit one control point deep (15 mm deep, four knot spans wide) read 64000.0 for its 63983.38 mm³: the boundary integral's panel along the face's edge spanned all 57 knot spans of the outer parameter, and once its refinement had split off one span at a knot line the 21 nodes of the rest missed the pit, so its error estimate passed. A boundary panel whose ends lie more than degree + 1 knot spans apart in that parameter is now halved until none does; the box reads 63983.3795013850 (exact: 64000 − 33.75 · (40/57)²). The ray caster's box for a freeform face was its samples' (z 18.87 to 21.13 here, below which the pit reached), so a void poking 2 mm into the pit was taken as inside; it is now the box of the control points over the knot spans the face's domain reaches, which certainly contains the face, and such a void is refused (the #609 limit). The effective-surface material side is no longer certified on a solid with such a void either: its probes read the solid by ray parity, which takes the void's inside for material, so the top of a void reaching into the pit was certified with its outward normal reversed (`Part::solid_void_misplaced` exposes the check).
- **A B-spline face with a C0 knot across the outer parameter of its boundary integral has its exact area (#629).** A boundary point just past a kink (an interior knot of full multiplicity across which the surface turns) was inverted from a seed on the near side, where Newton stopped at a stationary point of the distance, up to 1e-3 mm away, with its parameter velocity reversed: a steep bicubic sheet with a ridge across v read 1.2e-4 too much area, a flat one with a pure ridge 2.8e-6 too little, and sheets folded back on themselves at the crease up to all of it too little. Where an inversion lands in a knot span beside a kink, it is also seeded at its mirror image across the kink, and the one in whose tangent plane the edge lies flatter is kept: the edge lies in the surface on its own side and crosses the other side's tangent plane at the kink's angle however near the kink, where how close each lands says nothing (a folded sheet passes within the edge's tolerance). A knot line the control polygon runs straight through (a rational circle's, a smooth surface split into patches) is no kink. The ridged faces now agree with an independent tensor Gauss–Legendre integration to 1e-15, as do 31 kinked, folded, rational and random ones from the review that read up to 100% wrong.
- **Paraboloid tips and half lemons answer their mass (#599).** Two kinds of revolved B-spline faces refused mass, centroid and inertia where springrep 2.2.1 answers. A paraboloid cut 1e-4 below its apex had its rim points, 0.03 mm from the apex, inverted to the apex itself: Newton's method cannot move along a side that collapses to a point, so it stopped where it was seeded. An unhinted inversion that meets such a side and ends clearly off its point is now tried once more from the nearest grid point off every collapsed side, and that result is kept only where it lands nearer. A lemon halved through its axis has one loop, its two meridians from pole to pole. Its points at the poles carry no angle, and its two half-turn jumps there, as short either way, read as a whole turn round the axis or none, depending on round-off. Where a loop jumps half a turn across pole points exactly twice, those two jumps (along its two pole lines, in opposite senses) now cancel; every other loop is counted as before. On brep-conformance 2.0.1, 3.0.0 and 3.0.1, the corpus, NIST and the fixtures (13,800 files), 6 solids that refused now answer, within 1e-9 of closed forms. The half lemon matches its closed-form volume and area to 4e-13 (5e-15 before #651's pole steps). The reseed also moves face areas of cgb202, cgb242 and cgb243 by at most 2.7e-15 relative; their solids' mass is unchanged. A noisy 181° horn revolve (a disc tangent to the axis, edges off by 1e-9) is still refused, as on main. The reseed also makes some revolves that main answered refuse: in the review's 13,500 synthetic revolves, 41 (9 with edge noise of 1e-12 to 1e-9, 32 at the file's own 1e-7 tolerance, ordinary cone, hemisphere, lemon and apple wedges of 1° to 315°); none newly answers wrong (#653). Noisy horn revolves and brep-conformance 3.0.1 `tangent-to-axis-561faa1207cd6a22` are fixed below (#651).
- **A post foot whose edge passes within a degree of a ball's pole meshes (#637).** Such an edge is routed through the pole, so on a seam-only ball the foot's hole ran along the pole line the ball's own loop runs along, and the ball face was refused. The hole is now opened into the outer polygon along that stretch, reached and left along the meridians of its neighbouring points, and a fan from the pole over the loop's own chords closes the gap the routing leaves, so the face meets its neighbours (where no such fan closes it, the face is still refused, now saying why: when all of the hole but one point lies within a degree of the pole, or the routed stretch cuts across the hole so the loop's chords there do not all face the pole). The 4 refused faces in brep-conformance 3.0.1's posts-on-a-ball files now mesh with no folds and watertight parts, their areas 0.18–0.21% under exact, as their meshed siblings are (0.16–0.22%). On 5,547 corpus, fixture and brep-conformance 3.0.1 files: refused faces 30 → 26, open mesh edges 160,013 → 159,920, folded and unconverged unchanged; the 20 faces that change are all in those 4 files. `quiddity FILE` and `evidence` are unchanged.
- **A B-spline crease made from coincident control rows has its exact area (#649).** #629's kinks were only knots of full multiplicity, but a surface also passes through a row of control points, and can turn there, at a knot of lower multiplicity whose rows of control points living at it coincide (two coincident rows at a double knot of a cubic, say): its cross-derivative vanishes along the whole line. Boundary points past such a crease were inverted onto the wrong side, as #629 described, and the faces' areas were accepted 12% too low at a 30° crease and 72% to 79% too low at 5°. Such a knot line is now a kink too, where the polygon bends between the legs either side of the coincident rows, and #629's side choice applies. The review's 16 coincident-crease faces (quadratic and cubic, polynomial and rational, 5° to 150°) now agree with an independent tensor Gauss–Legendre integration to 1e-15, the rational ones within the reference's own error (1e-11 to 2e-8). No file of brep-conformance 2.0.1, 3.0.0 and 3.0.1, the corpus, NIST or the fixtures has such a knot line, so none changes.
- **A B-spline crease made from nearly coincident control rows has its exact area (#657).** #649 counted a knot line as a crease only where the control rows living at it coincided in every column to 1e-12 of the net's size. Rows 1.1e-12 to about 1e-7 of it apart turn just as sharply, within that much parameter of the knot, and so does a line where every column's rows coincide but one; their faces' areas were still accepted 12% too low at a 30° crease and 72% too low at 5°. A column now counts where its rows at the knot lie within 1e-3 of the control polygon's legs either side (a ratio, not a distance), and one such column is enough, since #629's side choice keeps an inversion only where the edge lies much flatter in it. The review's 33 near-coincident faces and 63 more (quadratic and cubic, 5° to 150°, one column up to 0.3 mm apart) agree with an independent Gauss–Legendre integration graded toward the knot to 1.2e-13, the rational ones as on main (within their references' error) and three refused as before, except where the turn is 1e-6 to 1e-4 of the legs wide: there the boundary quadrature's 1e-9 target leaves up to 6e-10 (the review's two faces whose rows coincide but in one column, 1e-4 mm apart; up to 2.6e-10 elsewhere), as main leaves on such turns where no side is wrong (1.8e-10 at 150°). In brep-conformance 2.0.1, 3.0.0 and 3.0.1, the corpus, NIST and the fixtures, one of 13,609 B-spline faces gains such lines (corpus `linkrods` face 33, a degree-10 surface whose knots cluster 1.8e-8 apart), and no value changes.
- **A whole sphere bounded by one vertex loop meshes, and fans at poles and torus apexes fold less (#636, #635, #603).** A sphere face whose only boundary is a vertex loop at one pole (`parts/frames/sphere`, both spheres of `multi_solid/brep_with_voids`, `parts/c2c392ec476f9440` face 6) was refused as spanning no area; it is now the strip between that pole's line and the other's, as a sphere with a vertex loop at each pole is (sphere: 1254.29 for 4πr² = 1256.64, watertight). Beside a pole or apex, refinement crowds points against a side until triangles are flat in parameter space: their three points lie along one curve of the surface and the triangle stands on edge, so its normal's sign is rounding, yet it was left out as folded, opening the mesh. Such a triangle (flat, or along one meridian from a pole), within half a degree of on edge and on no edge point, is now kept; one on an edge's points is still folded, so its chord is divided as before. A horn or spindle torus's apex is now one of the mesh's singular points, so the points where the face reaches it are one vertex. On 5,547 corpus, fixture and brep-conformance 3.0.1 files: refused faces 34 → 30, folded triangles dropped 66,444 → 65,413, open mesh edges 171,524 → 160,013, unconverged 43 → 43; 336 faces change, none in the pinned corpus, and none is refused, more folded, more open or unconverged. Of the 172 faces with folds at singular points, 129 now fold nothing (1,520 → 531 triangles). Kept fins add the area the dropped triangles had: 55 faces move up to 0.025% further from their exact area, 99 closer. `quiddity FILE` and `evidence` are unchanged.
- **B-spline faces that reach a side collapsed to a point are meshed (#632, #633, #634).** A closed B-spline sphere face bounded by its seam alone met both seam uses at one u and was refused as crossing itself (#632, the freeform twin of #623); a single-loop B-spline cap running once round u was not closed along its collapsed side and was refused (#633); a vertex reached and left at two places along a collapsed side had one uv for both uses and was refused as a jump (#634). Each now meshes: the collapsed side is run the whole turn, the cap's loop is closed along it, and a vertex keeps both uses where merging them would jump across the face. A half-turn sector reaching such a side (its loop jumping half a period there) is no longer taken for a cap. The normal on such a side is its limit from inside. In the brep-conformance 3.0.1 set, of the faces triaged under each issue, 11 of 23 now mesh clean for #632 (4 tiny polar caps are still refused, 7 faces keep folds at a pole or seam, 1 a seam crack), 22 of 33 for #633 (5 refused, 6 with folds or a hole) and 49 of 49 for #634. Mesh only; mass, centroid and inertia are unchanged.
- **A B-spline face's area is resolved where its area density varies quickly within a knot span (#601).** The inner integral of a B-spline face's area took one 16-point Gauss rule per knot span. That rule is exact for the flux and moment densities of a polynomial patch, but not for the area density |S_u × S_v|. On a steep span, or on a parabolic cylinder, it left up to 3e-7 of the area: 6.7e-5 on brep-conformance's height-field slab 074946, and 2.1e-6 on the sewn lens. Volumes were unaffected. A span is now halved while the area density's Legendre tail, read from the same 16 values, says the rule does not resolve it: up to four times freely, then only while each halving still shrinks that tail. A span that passes keeps exactly the old rule and result. All 40 slabs and the lens now agree with an independent tensor Gauss–Legendre integration to 1e-13 in ΔA/√A (the seven failing slabs were off by up to 4.7e-6). Face fingerprint areas move too: the twisted-ribbon fixture's B-spline face from 336.00901 to 336.00889 (exact), corpus `inventory_refusal/13975`'s face 1 from 4.7916 to 4.78591, still 3.8e-6 above an independent 4.785891644: its density vanishes at a seam edge, where the halving stops early (that solid's mass is refused either way).
- **A flipped ring-torus band between two parallels is refused where it bounds no solid (#626).** A ring-torus band between two parallels whose sense alone is flipped is measured as the rest of the torus, one face again, so #619's check did not apply, and the result was answered even where the shell bounds no solid (a band closed by a disk that cuts the tube: 256.714 for 296.193; a band closed by an annulus whose hole holds the tube's inner side: 184.596 for 224.074). For a ring-torus face bounded only by whole parallels, the solid, as read from a file, is now refused unless the face's measured area is that of the interval its parallels give, and the shell's winding number is 0 just outside the face at points across it, at its parallels, and at its extremes along and across the axis, where a tube poking only slightly through a neighbouring cylinder, cone or plane first shows (signed ray crossings against the faces as measured; e.g. a band poking 5·10⁻⁵ through a cylinder: 331.050 for 370.529). Where the whole tube lies inside the solid as written, the flipped band bounds that solid less the tube, and its value is that literal volume (e.g. a band closed by a cylinder, 333.413 = 372.891 − 2π²Rr²); a flipped inner band that the import repairs as inverted is likewise the tube less the solid (23.268 = 2π²Rr² − 16.210).
- **`DEGENERATE_TOROIDAL_SURFACE` is read as its torus (#598).** It was left unresolved, so every solid with such a face refused mass, centroid and inertia. springrep 2.2 writes spindle tori this way. Only the outer sheet is measured: a face on the inner sheet, or any face whose surface has `select_outer` false, stays unresolved and its solid refuses. On brep-conformance 3.0.0, 71 solids that refused now match springrep within ε ≤ 1e-7, and 3 that springrep cannot read back match the suite's own volume and area.
- **An inner-sheet face of a spindle `TOROIDAL_SURFACE` is refused (#613).** A face on the inner (lemon) sheet of a torus with minor > major was integrated as if on the outer sheet, giving a wrong volume, centroid and inertia (e.g. −77.5 instead of 2.0155). Such a face is now unresolved and its solid refuses, as for `DEGENERATE_TOROIDAL_SURFACE` since #598.
- **A solid read from a file with a negative volume is refused (#610).** A face whose sense alone is flipped against its shell (a B-spline sphere cap, a seamed or two-circle torus face) left a solid inside out or with mixed senses that the import's repair could not prove, and its negative signed volume was answered (e.g. −28.27 for 28.27). `solid_mass`, `solid_inertia` and `volume_centroid` now refuse such a solid, as they did since #607 only for solids that declare voids. A part built in memory, or a read part whose senses were changed after import, keeps its signed volume. The side net also checks the sense of a seam-anchored face integrated from its geometry (a spindle-torus cap) against its shell, so flipping it is refused even where the volume stays positive (a cylinder with a half-apple cap read 173.50 for 325.39). This also applies in memory: a seam-anchored spindle part with all its senses flipped now gives its negative signed volume instead of being refused, and a copy of such a mis-flipped file is refused instead of answering. Still answered: a flipped two-circle torus or sphere band, or a flipped seamed sphere cap, in a solid whose volume stays positive (#619).
- **A sphere or spindle-torus face whose sense alone is flipped is refused, also where the volume stays positive (#619).** A seamed sphere cap flipped this way was measured as the region on the other side of its rim, which does not hold its own seam (a cylinder with a hemisphere cap read 226.19 for 339.29, with the centroid of a dent). A flipped sphere zone between two circles, seamed or not, was measured as the two caps outside it, which are not one face (208.52 for 321.62), and so was a flipped two-circle band on a spindle torus, whose outer sheet a parallel splits in two like a sphere (240.71 for 319.66). A connected face lies on one side of each bounding loop: where a run of its bounding edges is a whole circle (on a sphere) or a whole parallel (on a spindle torus), every other edge of the face must lie on the side its integration took. A face that breaks this refuses its solid's `solid_mass`, `solid_inertia` and `volume_centroid`, for a solid as read from a file.
- **A small face far from the origin is measured (#616).** A cylinder of radius 0.5 about 1.85e5 mm from the origin (brep-conformance 3.0.1 `far-from-origin-cone-and-cylinder`) refused mass, centroid and inertia: the round-off of its edge points' world coordinates scattered their surface parameters by ~3e-11, beyond the side face's 1e-11 error floor. A face so refused is now integrated once more with its surface and edges translated to one of its vertices before the edge points are inverted (same parameters, integrand and floor). The solid now matches springrep within ε ≈ 1e-12. The stored geometry still carries that round-off δ, so a face is retried only while δ times its perimeter stays below 1e-9 of its area (a narrow face far out stays refused), and `solid_volume_refused` now also refuses a solid with such a face unless δ times its area stays below 1e-9 of its volume (a thin wall far out). Faces that answered before are not re-integrated.
- **A void that crosses its solid's outer shell is refused (#609).** A `BREP_WITH_VOIDS` void must lie inside its solid. A correctly oriented void reaching 5 mm through the wall of a 40 mm box gave 60500 for the 64000 box. Now mass, inertia and centroid return None (`Part::solid_volume_refused`) when ray parity against the outer shell finds a point of a void face outside it: its vertices, edge samples, an 8 × 8 grid over its parameters, and its extreme points along the axes, each outer plane's normal and each curved outer face's outward direction (from a cylinder's or cone's axis, a sphere's centre, a torus's core circle). A point on the wall, within 1e-6 mm, does not count, so touching and near-wall voids still answer. Ball voids crossing a planar, cylindrical or spherical wall by 1e-3 mm are refused in every orientation tried; a crossing that none of these points reach (a void face bulging past a B-spline outer face between its samples, #622) is not seen.
- **Seam-bounded spheres and single-loop B-spline caps are placed on the right side (#609).** A sphere bounded by one seam edge used both ways (a ball as many writers emit it) had a face domain of zero area, so rays never crossed it and its interior extremes were missed; it is now the whole sphere. A closed B-spline face bounded by one loop running round it (a spline sphere cap) read the region below the loop whichever side the face lay on; the loop is now closed through the collapsed side on the face's side, as a sphere's is through its pole. Seam-bounded spherical voids facing into the material are now proved inward and reversed (#607's `ball_wrong` gives 62563.24, not None), a B-spline cap with its sense flipped repairs as the analytic one does, and the centroid of a part with such a sphere moves by rounding (2e-16 → 0 on a concentric ball shell) as its box, and so its integration reference, is now the whole sphere's. Turned bodies that include such a sphere get their true diameter, which Draftwright draws: `whole_sphere.step.gz` `od` 0 → 2.943 and `multi_solid/sphere_and_box.step.gz` 0.608 → 2.655. #610's `bs1_flip.step` is now repaired and answers the cap it bounds (28.274), not refused. On 14,446 brep-conformance, corpus and fixture files, 283 differ from main: 4 crossing voids refused, `ball_wrong` and `bs1_flip` repaired, 10 newly answering where they were refused (sewn cone, paraboloid tips, revolves tangent to the axis; within 2.3e-12 of springrep 2.2.1), and 267 centroid-only changes (against springrep: 7 closer, 252 unchanged within rounding, 1 farther by 1.3e-14; 4 without a reference move by rounding).
- **A ball bounded only by its seam, and a sphere zone between two circles, mesh (#623).** A sphere face bounded by one seam edge used both ways from pole to pole (a ball as many writers emit it) reached each pole and left it along the same meridian, so its pole lines had no length and its loop bounded nothing: `Part::mesh` refused it (`whole_sphere.step.gz`: "spans no area") or meshed a sliver of folded triangles (brep-conformance 3.0.1's r = 4.39 ball: area 2.98 against 242.6, 295 triangles dropped). Such a visit to a pole, the loop's only one there, now runs the whole turn round it: that ball meshes to 242.19 (4πr² = 242.64) and volume 354.0 (355.4), watertight, nothing folded. A seam reaching a pole from the rest of a face is read the same way (split, cut and lens spheres). A zone bounded by two circles alone had each circle closed through a pole as its own cap, about three times its area (25.1 read as 74.6); it is now the band between them. A post's foot whose loop runs along the pole line of such a ball is still refused, now as "an inner loop runs along a pole line of its outer loop". On 5,547 corpus, fixture and brep-conformance 3.0.1 files, 254 differ, none in the pinned corpus: refused faces 290 → 118, folded triangles dropped 612,572 → 139,969, no face newly refused. Edges shared with the newly meshed faces are thinned to their needs, so neighbouring faces retessellate: 20 that met 1% of their area before still do, and 4 beside posts on a ball close their gaps while their area moves by up to 1.2% (chord sag). The parameter bounds of those spheres are now right, so `quiddity FILE` and `evidence` change on three fixtures: `sphere_lens` and `split_sphere` turned bodies get their true length and diameter (lens od 3.98 → 6.8777; split sphere od r + d = 3.5643 and length 2r = 4.2103), and `spherical_box_face` its whole stock box, 10.767 mm on every side (y was 7.569), as OCCT gives. With the corrected box its recognition changes from pads/risers to three `step_levels` on a `stock_box_notched`.
- **Thread run-out ribbons mesh to their area, or are refused (#639).** 44 thread faces of corpus `threaded_connector_109` meshed with up to ten times their area and 2,309 folded triangles (face 3: 0.0063 against 0.00063). Their boundary samples invert correctly; the cause is the chords. The faces are ribbons at most 5 µm wide, some only 0.004 to 0.02 µm, and their edges were thinned to the part's 0.46 mm deflection, so chords 2.5 mm long sagged 15 µm across them: the triangles covered the lens between the two sides' chords and folded where one side's chord crossed the other side. A face whose triangles still fold over its own boundary chords after the split rounds now has its edges unthinned, down to their samples, and every face on them is meshed again (falling back if that leaves a meshed face unmeshed). 40 of the 44 now mesh with nothing folded: 30 within 0.4% of their exact area (e.g. face 8, 0.333 → 0.1003 for 0.1003) and 10 at 2.5% above it, the sag of their samples' own chords. Four slivers (faces 3, 16, 138, 140), at most 0.02 µm wide beside samples 0.16 mm apart whose chords sag 0.06 µm, still fold even unthinned. Such a face, unthinned, is refused as "narrower than its boundary chords' sag" where the triangles left out cover a tenth of its kept area or more, or where its triangles' area differs by more than half from their area at their corners' surface points (its edge points stand off the surface by more than it is wide). Before, these four showed 2 to 10 times their area. Eight 4 mm ribbons beside an edge of only 17 samples (faces 25, 34, 73, 83, 92, 94, 121, 130) meet the second test and mesh, as for any refused face, with their edges' spatial samples: within 0.4% of their area. The 25 faces that share those edges retessellate: their areas move by up to 0.3 mm² (on 1336 mm² faces), closer to exact on 21. Their open mesh edges close, except on the four faces beside the refused slivers. On 5,551 corpus, fixture and brep-conformance 3.0.1 files, only this file's mesh changes: refused faces 118 → 122, folded triangles dropped 139,969 → 137,660. `quiddity FILE` and `evidence` are unchanged on the pinned corpus and fixtures. Meshing one face on its own (`Part::triangulate`) also changes cgb242's faces 420, 424, 428 and 431: no folded triangles (main had 4–6 each), about 8× the triangles, and the area error goes from −0.27…−0.38% to +0.23…+0.31% (no larger); its `quiddity FILE` is unchanged. Meshing threaded_connector_109 costs 85% more instructions.
- **Lower peak memory for large JSON outputs (#723).** `file_api::json` appends the final newline to the pretty-printed string, avoiding a second full copy. The output bytes are unchanged.

### Known

- **Sliver B-spline faces read 2e-7 low (#728).** On `threaded_connector_109`, 28 sliver faces of 3.3e-8 mm² are each 2.06e-7 relative low. The part's totals are unaffected at 1e-9.
- On five faces whose own pcurve strays from 3D edges lying on the surface, the projected area disagrees with OpenCascade, which reads the pcurve: cgb202 face 1519 (+2.9e-3), cgb217 face 96 (-1.3e-3), cgb242 faces 356 (+5.7e-4) and 510 (-8.8e-6), cgb243 face 237 (-1.4e-4) (#731).
- The mesh of a face corrected here still follows the file's trim (cgb243 face 543: 0.4835 mm² against its 0.5444 mm²).
- Beside a collapsed side (a pole at a loop vertex), a face's projected edges still leave it short: cgb243 face 543 by 1.5e-3 and cgb242 face 517 by 1.4e-4 (#729).
- **Mesh folds left for a later release (#635):** torus faces crossed by their apex line, the 9 remaining sphere-pole faces, cone apexes, slivers inside freeform faces and at torus cusps. No measured number is affected.

## 0.7.2 (2026-12-10)

0.7.2 fixes silent wrong mass properties. A measurement haecceity cannot make correctly is now refused (`None`), never answered. No public Rust or Python API is removed or changed incompatibly. haecceity gains `Part::net_refusal` and `Part::solid_volume_refused`. quiddity gains `FrameRefusal::VolumeRefused` (`"volume-refused"`).

**Output changes.**
- NIST `nist_ctc_04_asme1_ap242`: fillets 101, 103 and 104 move by 0.001 mm (`at` y 307.588 → 307.589), in both `quiddity` and `evidence`. This comes from B-spline edge sampling that now reaches the exact curve (#594).
- NIST `nist_ftc_10_asme1_ap242-e2`: a fingerprint centroid z moves by 7e-15.
- Corpus `inventory_refusal/13975` (kept for its broken boundary): face 3 is now unmeasured, so its frame scale changes (#591).
- Otherwise, apart from #564's fingerprint axes below, `quiddity FILE` and `evidence` are unchanged on the 878 pinned corpus and fixture inputs.
- **Step-level fingerprint axes (#564).** The fingerprint `axis` of step levels changes in `quiddity FILE` and
  `quiddity fingerprints` on 370 of 843 inputs (138 of the 181 corpus files, 232 of the 662 in-repo
  STEP fixtures), e.g. [1, 0, 0] → [0, 0, −1]: it is now the level's true direction. Evidence is
  unchanged. `correspond` keeps every feature and face map, class and verdict on the 843 inputs
  against themselves and the 27 revision pairs both ways; alignment fields and match costs move,
  and on 30 parts compared with themselves `alternatives` gains face maps (every map main gave is
  kept), with `alignment.symmetric` now true on 5 of them (e.g. retaining-ring-din471-m10,
  radial_fin_housing) and flanged spools taken as 6-fold. Fingerprints stored by 0.7.1 or earlier read these levels' axes
  differently, so `correspond` does not compare a step level's axis across fingerprint versions or
  producers (a stored 0.5.5 fingerprint of an unchanged part stays unchanged); fingerprint the
  stored part again to have its levels' axes compared.
- On brep-conformance 3.0.0, `chamfered-threaded-rod` goes from 30340.6 to the correct 2208.39, and no solid gets worse. 2.0.1 is unchanged.

### Fixed

- **Wrong-side face integrals are refused (#591).**
  - Each face's integral is checked against the side its STEP file gives. The file is read alone: loop directions from shell parity, anchored by seamed faces, and polarity from the open faces. A face integrated over the other side, or whose senses contradict its shell, is refused: its face mass, moments, solid mass, centroid and inertia are `None`.
  - Before, such faces silently gave the complement. A 270° torus wedge gave 6.43 where it is 44.41, and a box with one face's sense flipped gave volume 4 where it is 6.
  - A shell inverted consistently still answers. Computing the refused complement cases correctly is #606.
- **A horn torus through its apex is routed like a sphere pole (#593).** Faces through the apex spanned the wrong angle.
- **A pole-to-pole revolution cap is integrated from the pole its loop reaches (#592).** Caps whose loop ran the wrong way, or that ended at the other pole, came out as the complement or the wrong region.
- **B-spline edges are sampled within tolerance (#594).** Sixteen uniform seeds with midpoint checks could miss whole windings: a 32-turn helix came out as 38 mm of a 657 mm edge, and the threaded rod's volume was 14 times too large. Each accepted chord is now proved within 2e-4 mm by the Bézier convex hull. 115 edges change over 9,135 files, all of them previously out of tolerance. Cost is at most +3.4% on the read path.
- **A declared void never adds volume (#607).**
  - A void shell written inward and also wrapped in `ORIENTED_CLOSED_SHELL .F.` was read as extra material: 1207.9 where the volume is 792.1. Once the outer shell is outward, such a void is reversed if ray parity proves it, and recorded as the input repair `solid N: wrongly oriented void shell reversed`.
  - Otherwise the solid is refused: mass, inertia, centroid and frame origin. That includes voids with mixed face senses, and solids whose outer and void volumes don't add up.
- A step level's fingerprint axis is its height direction in the file's axes. A level along the
  frame's z publishes no `height_axis`, and its fingerprint had no axis; a level along the
  frame's x or y kept the frame's letter, not taken through the frame's motion (flanged_spool's
  horizontal level at z = 130 read [1, 0, 0]). An axis-less level paired by its position alone,
  so pump-rotors-idler moved by `rot_zx_moved` was aligned by a turn 1.5° short of a half turn
  about its gear axis that swapped two mirrored levels: all 17 cylindrical profiles came out
  adapted, positions moved about 2 mm, and 102 faces were not carried to themselves. It is now
  aligned by the motion itself (12 of 12 anchors), every profile and face carried to itself.
  Default correspondence, which recognises in the part's inferred frame, reads it unchanged
  under that motion and under `rot_x90`. Read in the caller's axes, its levels and risers still
  differ once the gear axis is horizontal, as for any part turned so its Z is no longer vertical:
  those families are read along world Z by specification (docs/correspondence.md, "Limits")
  (#564).

### Known

- A void crossing its outer shell is answered rather than refused (#609).
- Flipped B-spline caps in solids without voids can answer a negative volume (#610).

## 0.7.1 (2026-12-09)

The code of 0.7.1-rc.3, unchanged. Changes from 0.7.1-rc.2 follow; the rc.2 and rc.1 entries
below cover the rest since 0.7.0. No public
Rust or Python API is removed or changed incompatibly: haecceity gains
`measure::between_axis_values` and three `MeasureRefusal` variants (the enum is
`non_exhaustive`), and `between` now measures from a cylindrical reference it used to refuse.

**Output changes since rc.2.** Boss heights that lie exactly half-way between two published
values read 12.06, not 12.07, on three NIST files (#563). Turned-body fingerprint sizes no longer
depend on placement or axis sense (#562), so fingerprints stored by rc.2 or earlier can read an
unchanged turned body as adapted: fingerprint the stored part again. Planner inclined-plane tilts
move by at most 5e-9 (#577); the plan is unchanged. The PMI reader binding stays
`haecceity-pmi-read/21`.

### Added

- `dimensioning::Input::location_direction` gives a stated location between the parallel axes
  of two holes or pattern centres a direction when their offset spans two principal axes: the
  offset itself, from `from` toward `to`, square to both axes (the direction
  `haecceity::measure::between` measures a centre distance along). It was `None`, so a caller
  could not state the centre distance between two diagonally placed holes. Offsets along one
  principal axis, plane and datum directions, and points without a hole axis are unchanged;
  nothing is snapped to the larger offset (#574).

- `haecceity::measure::between` measures from an axis: when the reference faces are all
  cylindrical it gives the perpendicular distance from their axis to the parallel axis of the
  target cylinders, a centre distance between two holes, bosses or bores (`Target::Axis`). The
  same measurement on stored values is the new `between_axis_values(from, to)`; `between_values`
  is unchanged. New refusals `ReferenceNotOneAxis`, `AxisNotParallel` and `SameAxis`. Results
  from flat references are unchanged; a cylindrical reference that was refused
  `ReferenceNotFlat` now measures when its targets are cylinders (#572).

### Fixed

- The planner's inclined-plane tilts (`Inclined.inclination_deg`, `InclinedLevel` tilts) are read
  on the 8-decimal grid fingerprints use. `acos` can differ by an ulp between platforms' maths
  libraries, so a native macOS (aarch64) build and a wasm32 build gave different planner inputs
  for the same part (30.000000000012566 against 30.000000000012562 on a hexagonal stock's 30°
  flanks). Tilts move by at most 5e-9, e.g. to exactly 30; the plan is unchanged (#577).

- A turned body's profile no longer depends on where the part sits. A torus face whose range
  ends within round-off of an axial turning point was cut there, leaving a zero-sweep sliver arc
  that one placement had and another did not (or had at the other end), so a translation or
  rotation changed the profile's segments and its fingerprint sizes. A turning point within model
  precision of an end is now that end (#562).

- A turned body's fingerprint sizes no longer depend on which way its axis points. Choosing the
  sense to list its profile in, a reversed zero (`-0.`) compared below `0.`, so whenever the
  first profile row was symmetric the reversed listing was taken, whichever it was: the same
  body read with its axis the other way round listed its profile the other way round.
  Fingerprints stored by 0.7.1-rc.2 or earlier can therefore read an unchanged turned body as
  adapted (`sizes.profile.*`); fingerprint the stored part again (#562).

- A boss whose height lies exactly half-way between two published values now rounds the same
  wherever the part sits. Placement round-off put the length either side of the half-way point,
  so one placement read 12.07 and another 12.06, and correspondence called the bosses adapted.
  The length is read on the fingerprint grid before it is rounded, which publishes 12.06
  everywhere. Boss heights change from 12.07 to 12.06 on NIST ftc_06_asme1_rd and
  ftc_06_asme1_ap242-e2 (recognition and evidence) and stc_06_asme1_ap242-e3 (evidence) (#563).

## 0.7.1-rc.2 (2026-12-08)

The second release candidate for 0.7.1, for testing. Changes from 0.7.1-rc.1 follow. No public
Rust or Python API is removed or changed incompatibly; JSON gains optional fields only.

**Output changes since rc.1.** Recognition output (`quiddity FILE`, `evidence`) changes on some
files; each change was reviewed before it merged. Every turned-body profile segment at one axial
station now runs from low to high radius, whichever way the frame's axis points (#545).
Mirror-flank risers meeting at a hex corner merge into one riser (#503). The dimensioning plan no
longer reports a hole's depth as "bottom is unknown" when a specified depth states it (#560).
Recognition, `correspond` and the planning frame no longer change with the part's placement for
several more causes (#503, #504, #505). `Part::mesh` meshes more closed shells watertight (#510).
Analyses stored from rc.1 can therefore differ: analyse the files again.

**PMI reader binding** is now `haecceity-pmi-read/21` (was /20), since `pmi read`'s finding for
a derived feature's explicit geometry is worded in full (#519). A PMI document read by rc.1 is
accepted, with a finding for any item this reader reads differently.

### Added

- `quiddity serve` answers `pmi_read` (`step`, optional `part`) and `validate` (`step`), with
  the JSON `quiddity pmi read` and `quiddity validate` write (#522).
- `LayoutOptions::clear_space_beside_text`: on request the callout layout keeps a clear space
  beside each callout's text start and reports it as `Graphic.clear_space`, the same when the
  callout is read back from a written file's annotation placeholder (#431). Off by default.
  `json::presentation::read_with_form_and_layout` reads a file written with such options back by
  form against the layout for the same options. Unless the caller sets
  `LayoutOptions::draws_in_clear_space` (it draws in the space, an inspection balloon say), each
  label stands centred in its slot, the label and its space, so a viewer drawing nothing there
  shows it centred; `ClearSpace.centred` says which, and read-back with the same options finds the
  slot either way. A measured dimension's space stands beside its value text, in its dimension
  line's break, the text moved along as far as that needs; centred, only its value text moves.
- `quiddity::pmi_json::reader_differences(&Document, &PmiRead) -> Vec<Finding>`: for a document
  read by another reader version, a `conflict` finding for each item of its parts that it and
  this reader's reading of the file do not both state, compared as stated
  (`differences_as_stated`); `entity` is the item's kind (`"dimension"`, `"tolerance"`, …) and
  the detail gives the item as that side has it. Empty for a document of this reader.

### Changed

- `Input::from_recognition` and `from_recognition_with` no longer carry every face's master
  integrals into the planning frame on a part with STEP master pcurves; the face masses the
  planner reads are integrated there on demand (haecceity
  `Part::transformed_for_recognition_view`). The input is byte-identical on the corpus and the
  in-repo STEP fixtures, and `from_recognition_with` costs about a third less on such parts
  (GRM-03 2.38G → 1.62G instructions) (#553). As a side effect the old path filled the
  caller's part's master moment and mass caches; it no longer does, so a later `face_mass` on the
  caller's part integrates afresh. On a face with no master boundary that value can differ from
  the one the old path left, and it no longer depends on whether `from_recognition` ran first.
- `correspond` keeps the files' own placement when it explains the change about as well as the
  best other alignment: when the identity, by the same inlier test, keeps fewer anchors than the
  best motion but at least nine-tenths of them (`Thresholds::file_placement`, 0.9) and at least
  three. The gramil shaft shortened 2 mm at its far end is again compared as it lies in its
  files, as 0.7.0 compared it (then unaligned, now aligned at the identity): the far end's plate,
  slot and risers moved X −2, with no whole-part motion and the cutter end's Ø1.6 hole, channel
  and section recess unmoved; 0.7.1-rc.1 aligned on the far end and moved the whole part X −2.
  No other revision pair's reading changed (#514).
- A long one-line knurl or thread callout or feature note (wider at the part's text height than
  32% of the part's extent) is now also broken at its spaces, not only after its semicolons:
  after each "; ", any line still wider than 20 text heights (about 25 capitals, on every part)
  is wrapped greedily at its spaces, never inside a word, nor between a number and its unit
  ("2.5 mm") or beside a dimension "x" ("M5 x 0.8-6g", "drill x 3.8 mm"); a word or such a run
  wider than that stands whole on its own line. A long note with no semicolon, drawn before as
  one line that could run past the part, is now drawn on several. The lines made do not count towards the three-line
  paragraph rule, so the text keeps the part's text height; the graphic's text, name and text
  cell still state the one line, and its text placement's box holds every line drawn (#497).
- The general-notes block, when it has to slide down past other annotation ink, now keeps the
  same clearance from that ink as from the part (two text heights); it stopped a tenth of a text
  height from it. A block that is clear where it first stands does not move (#497).
- A PMI document read by another reader version is no longer refused. `pmi_json::check_against`
  (signature unchanged) still refuses another file (`binding.sha256`) but not another
  `binding.reader`; `pmi check` re-reads the file and adds a `conflict` finding to the
  document's findings for each item this reader reads differently, e.g. "the document
  (haecceity-pmi-read/19) states this dimension, which haecceity-pmi-read/20 does not read
  from the file: size Diameter of [face 55] …" and "haecceity-pmi-read/20 reads this dimension
  from the file, which the document (haecceity-pmi-read/19) does not state: …". `pmi write`
  and `brep --pmi` write the document as it states; the same findings come first in the
  `findings` that `pmi write --mode replace` prints (add and remove keep the file's items, so
  they are not compared), and in a new optional `pmi.findings` list in the JSON
  `brep` prints.
  The 0.7.1-rc.1 notes above that a 0.7.0 document (reader /19) "is refused" and that
  `check_against` "refuses a document read by /19" no longer hold: such a document is
  accepted, with a warning for each item this reader reads differently. The document format
  version is unchanged.
- Face evidence reuses the ordered instance faces from circular pattern discovery in the same
  inventory, including when no pattern was found.

### Fixed

- `Part::mesh` meshes more closed shells watertight (#510). An edge running through a
  sphere's pole or a cone's apex takes the pole as a point of its own only where a face of the
  edge with that pole does not take a vertex of the part as it; it was added whenever the edge's end vertex was
  more than a thousandth of the deflection from the pole, so a vertex up to a degree from a
  sphere's pole had the point in one face's boundary only. A cone face that runs to its apex (a
  drill point) is triangulated unrolled about the apex, in the cone's own lengths: in scaled
  parameters the apex is a line, and triangles fanning from near it ran up a generator and
  folded in space. And where a face's triangulation cuts off an ear of its boundary that stands
  less than a thousandth of the deflection from its chord (a kink where an edge's end lies off
  its curve), the chord is flipped away, so the face beyond the edge cannot use it too.
- The dimensioning plan no longer reports a hole's `bore.depth` as conveyed with "bottom is
  unknown" when a `specified` depth of that hole (matched as specified requirements replace
  generated ones) states it; the specified depth is carried as before.
- `dimensioning::Input`'s planning frame snaps its origin's near-zero components to zero, as
  publication does: the material centroid carried last-ulp libm noise that differed between
  native and WASM builds, breaking Draftwright's WASM/native parity on parts centred on the file
  axes. Off-axis origins can still differ in the last ulp; #556 tracks the general fix.
- Recognition and `correspond` no longer change under rigid motion for four more causes (#503).
  `correspond` carries a coincident copy of a feature or face (a part holding the same solid
  twice in one place: same fingerprint, same position within tolerance) to the copy of the same
  number instead of calling it ambiguous, and a
  match that changes nothing is no longer ambiguous with a candidate that would change (two
  coaxial holes Ø12.5 and Ø12.0). Where every anchor of a turned part lies at one point (three
  coincident copies), the turn is resolved about the alignment's own free axis, not a line from
  round-off; this fixes a wrong half turn and a 0.25° misalignment. A turned step's fingerprint
  position lies on its own span, so two steps sharing one band face (a hub either side of a web)
  are told apart. Faces whose riser records are equal (two mirror flanks meeting at a hex
  corner, whose ramp records drop their envelope positions) were merged only when their heights
  were bitwise equal, so round-off decided by placement; their heights now need agree only
  within the coordinate floor. `golden_polygonal_stock` and two passage fixtures report 2
  risers instead of 4, and gt2-pulley's evidence 4 instead of 8.
- Turned-body records: every profile segment at one axial station runs from low to high radius,
  whichever way the published axis points. A plane shoulder ran from rim to axis when the axis
  was reversed, and a degenerate torus sliver at one station could run either way (#545).
- Recognition no longer depends on how a part is turned where a measurement direction came
  from x-y-z order (#505). A box volume probe is sliced across its longest side with lines
  along its middle one; a quarter turn changed the direction, and on NIST FTC-11 only one could
  be resolved, so the turned part gained a pocket and a section-recess refusal. Support coverage
  ignores a band across its lines no wider than the chordal error, as it already did along them;
  NIST FTC-06's pockets 38/40 and 49/51 now project as rectangular channels instead of
  refusals, in every placement.
- `Classifier::new` classifies against the faces of the part's solids, leaving out a surface
  model's faces (construction surfaces carried beside the solid), which bound no material: a
  ray crossing one flipped its parity, so the probe rays disagreed and points could be
  misclassified. Seen on the AP242 editions of nist_ctc_02 and nist_ftc_10 (#499).
- A clear space's `clear` flag read back (`read_with_layout`, `read_with_form_and_layout`) is the
  layout's, as it was before the save (#518): a callout that stands where the layout places it,
  matched by form against the file's B-rep, reports whether the layout found it a spot clear of
  the part and the other graphics. Read from its ink alone, a space over the part's edges read
  clear. Any other callout keeps the ink rule.
- Hidden-line projection: a stretch of a closed spline edge that starts at the curve's seam is
  drawn exactly within the curve's knot domain. Its range could start at the domain's far end
  and run on past it, where the exact curve stops, so the drawn curve fell short of the stretch
  by up to 6 mm (a closed edge seen in a corpus part). A stretch that crosses the seam is drawn
  by its points (#500).
- Corpus-walking kernel tests no longer depend on the corpus's size or order (#498, #499,
  #500). `tests/fixtures/corpus_first100.txt` lists the first corpus's 100 files: the classify
  parity sample keeps their seeds and seeds any other file by its name; the drawings
  exact-curve floor is measured over them, later parts held to the per-part rule; the upgrade
  check still checks all 100 and their counts, and passes over files already AP242.

- A planar volume probe (a box, a straight-sided prism or an all-planar solid) no longer splits
  each slice where the planes of two faces meet outside either face. A many-sided blind pocket's
  cavity check sampled ~28,000 lines per slice, nearly all at such points; the 194-sided
  pocket's evidence run now takes about 1/19 of the work. Answers are unchanged (#530).
- `fills_at_most` tries the widest slabs first when it looks for an early answer. It tried them
  by position, so a box and its mirror image could differ about 20-fold in cost; answers are
  unchanged (#529).
- `pmi write --mode replace` (with presentation removed, the default) no longer keeps a source
  callout that presented a replaced shape aspect when its other links go only to shape aspects
  the reader skips (no geometry, nothing but the callout uses them): those links go with it
  (#517). On NIST FTC-08 the source L1 and L2 labels no longer stand beside the generated ones
  (69 callouts read back, now 67: the 65 written plus the hatched L1–L2 region and the general
  notes block). The generated L2 label moves, as it no longer avoids the old one.
  No other NIST AP242, CAx-IF or KTH file's add, replace or remove output changes.
- `pmi write` no longer draws a part's notes a second time when the file keeps a source notes
  block that presents them (#517). A kept source callout linked to a read semantic text holding
  numbered notes takes the notes it states (the same item, or whole notes equal once NX markup
  is stripped); a general note it does not state is added to its own callout as one more
  annotation occurrence, named by its text, under the block's lowest ink along its text
  direction, left-aligned, numbered on, at its text height (estimated from its filled-triangle
  text). A feature note it states only in part keeps the rest as its feature note. The written
  "PMI callouts" model holds the block's annotation plane and links the block to its notes item,
  so a second replace of the written file finds the block again and draws nothing more. On
  NIST FTC-08 replace and add no longer write the generated notes callout beside the NX block
  'Note (55)'; no other generated callout moves, and no other NIST AP242, CAx-IF or KTH file's
  add, replace or remove output changes. The preview (`json::presentation::generated`) has no
  source file and still lays the notes out.
- `correspond` no longer lets hypothesis order or round-off choose between a symmetric part's
  twins (#503). Of motions equally near the identity (within the position tolerance as a
  fraction of the scale), the one taking more faces onto the face of the same number wins, as
  exporters usually keep the face order; then the motions alone decide, by their rotation's
  entries, then their translation, smaller first. The rule applies in the RANSAC choice, among a
  turned part's equal turns and for the free turn. A hypothesis that leaves the turn about a line
  free is judged by its nearest turn. Risers and step levels, read in the frame's axes, no longer
  decide between a motion that keeps the axes and one that turns them: corner-bracket-2020 turned
  90° about X is now aligned by that turn and `symmetric`, not by a twin farther from the
  identity. `quiddity FILE` and `quiddity evidence FILE` are unchanged on the pinned corpus, the
  81 newly pinned files and the in-repo fixtures. `quiddity correspond` changes on 3 of 912 pairs
  (the revision pairs, `prismatic.step` against each `prismatic_*` fixture, and every one of
  those files against itself):
  - `lm8uu.step` (corpus) against itself: `symmetric` with a half turn about Z becomes
    `unchanged` with the identity; every feature and face carried onto itself.
  - `prismatic.step` → `prismatic_axis_x.step` (a remodelled part, every face adapted, numbered
    differently): the other twin, −90° about Y instead of +90°, translation z +10 instead of −10,
    which keeps face 2's number where main's kept none. Faces 0→4, 1→0, 2→2, 3→6, 4→9, 7→3, 8→7,
    9→5 (were 0→5, 1→9, 2→3, 3→7, 4→0, 7→2, 8→6, 9→4); carried fillet_chains 0→0, 1→2 (were
    0→1, 1→3) and fillets 0→3, 2→2 (were 0→1, 2→0), and the `questions` name them.
  - `prismatic.step` → `prismatic_scale3.step` (every face orphaned): translation z +20 becomes
    −20, and `fillet_groups/0`'s old position follows it (z +20 → −20); no map changes.
- A feature note's written callout draws NX's "between" markup `<#h>` as the ASME Y14.5 between
  symbol (↔): NIST FTC-08's `L1<#h>L2` now reads `L1↔L2` in a viewer. The semantic text keeps
  the source's string (#516).
- `file_api::recognise_with_evidence_file`/`_bytes` (Python `recognise_with_evidence`),
  `file_api::evidence_file*` (`quiddity evidence`) and Python `evidence` no longer hold a second
  copy of a STEP part's geometry when the file has master trims: the loaded part is converted to
  its recognition form in place, as `quiddity FILE` already did. Output is unchanged (#527).
- Recognition no longer depends on the part's placement in two ties (#504). A boss whose two
  ends are alike takes its free end from the part's face numbering, not from the file's axis
  sign. A circular face pattern whose sectors fit at more than one phase keeps the grouping
  that comes first in face order. The 100 pinned corpus files are unchanged. Among files new
  to the corpus, fork-lever and rocker report boss 0 from its other end (axis and location
  negated), and the evidence of 8 others regroups a pattern's instances or moves a boss's end.
  Changed answers on in-repo fixtures (no count, family or defining-face change):
  - Boss reported from its other end, axis negated and location moved, in `quiddity FILE`:
    flats_low_tab, golden_chamfers_fillets_and_flats, grooved_bore_sawn_6_5, grooved_bore_sawn_7_4,
    modelled_threads/left_two_start, parts/e1da410e93e1147c, parts/passages/333674e82da34d66,
    parts/passages/acc8819c5ab11f7a, radial_fin_irregular, radial_fin_short. In evidence only (with
    host faces following on most): ap214_product_type, bar_chamfered,
    brep-conformance/rims_cylinder_two_chamfers, correspondence/flat_translated.old,
    flats_finned_shaft, flats_split_boss_through_block, parts/7bac44f35e36aaa8,
    parts/9a5f38a8c0fbe938, parts/e66bb72e930f6a46, radial_fin_notched, radial_fin_tube,
    taper_control_chamfer, turned_body_disc.
  - A circular face pattern's instance faces paired one face differently, in evidence only:
    golden_repeating_radial_profile, radial_fin_octagon, radial_fin_tube, and parts/
    0ab132122e777dd6, 2e976b10b66eb8dc, 30c17a17d0a72260, 929d80de4a488f54, 93bb4b9e34f2a7ef,
    9bf8ce472067c7ac, a002c0adc2b690f1, aee28d61f66a2033, b4955f88525ea716, ef892d1a5bf4e67d,
    fac899fa3b5ad260.
- A STEP file named with an upper-case `.GZ` (`PART.STP.GZ`) is gunzipped like `.gz`, in
  `quiddity`, `quiddity serve` and Python (#524).
- The `pmi read` finding for a derived feature's explicit geometry no longer stops
  mid-sentence: "…the derivation is kept without it" (#519).
- A part frame's gauge representatives now move with the part (#503). Where the part leaves an
  axis's sign, an axial roll or the sign of a tied oblique bisector unobservable, the
  representative was taken from the file's axes, so turning the part changed its working frame
  and with it gauge-chosen record ends, sections and pattern orders (bearing 608ZZ, SK08, elbow
  duct, pipe flange, pump cover and others among the newly pinned files). The part's own faces now
  set them: the class's first face off the origin's plane, else the part's first face centroid
  (then edge start) off it, and for the roll the first face centroid farthest off the axis.
  This changes the unmoved frame where the file's axes had chosen otherwise: cadgenbench
  flanged_spool_132 (its chamfers' positions turn about the axis with the roll), GRM-03
  thumbwheel (frame y and z, and riser 0's height axis, origin and position), string_post (gauge
  full to orthogonal), and the fixtures golden_oriented_slots, filleted_plate_with_holes and
  parts/3f89fd15d4993366 (frame y (0, 1, 0) to (0, −1, 0), and z with it; records ordered along
  the frame follow). Where the roll now turns a turned part's frame off the file's axes, its
  `body_key` and turned-profile `body_bounds` are written in the converted
  `{origin, axes, bounds, …}` form instead of the file-axis array (spool_fits among the
  fixtures), so a record stored from 0.7.1-rc.1 differs from a fresh one.
- Frame inference no longer lets the material origin's ~1e-9 round-off pick a symmetric axis's
  sign or the rank of mirror-image axes: face offsets are compared on the coordinate floor's
  grid, not to 9 decimals (pump rotors, guide bar, LM8UU) (#503).
- A prismatic pocket's section starts at the same corner wherever the part sits: corners whose
  first coordinate agrees to round-off are ordered by the second (electronics enclosure) (#503).
- A bounded riser ramp spanning exactly a tenth of its body is structural wherever the part
  sits; a translation's round-off had dropped the l-bracket's gussets (#503).
- A face's mesh now covers the face, not most of its surface: a spherical cap closed by a seam
  meridian to its pole, whose seam circle starts a rounding error short of a turn, took its line
  pcurve a turn along, past the pole (control-knob face 29: 68573 mm² meshed for 719 mm²); a
  seamless torus band wider than half a turn was meshed as the complementary band (NIST FTC 11
  e3 face 3: 978 mm² for 797 mm²). A sphere's trim interval must now keep its latitude within
  the poles, and a torus band's loops are placed on the face's side as its parameter bounds
  place them; a contractible hole in such a band is placed round the band as they are (#501).
- A face bounded by two loops that each run round a cylinder is measured wherever the part is
  placed (#502). Where one loop starts at the parameter halfway round the other (KTH cutting
  tool face 34), the turn's rounding left a gap of a few ulps between that loop's two ends, the
  containment ray from the other loop's midpoint passed through it, and the face's side was
  read the wrong way round: the moved face had no area, and the part frame was refused.
- A face whose inner loop's first point is not inside its outer loop as thinned is no longer
  refused as "an inner loop lies outside the face's outer loop" when another of the loop's
  points is inside: the loop is placed by that point, and a crossing is retried with the edges
  thinned less, and still refused if it crosses at the finest (#506). An annulus 0.09 to 0.27 µm wide between a circle and the B-splines round
  it, narrower than its boundary chords' sag, now meshes and is anchored; so do walls holding a
  bore circle tangent to their outer loop (`tests/fixtures/parts/349d4f2a44971104.step.gz`
  faces 1, 3, 5 and 7).

## 0.7.1-rc.1 (2026-12-04)

A release candidate for 0.7.1, for testing. Changes from 0.7.0 follow. No public Rust or Python
API is removed or changed incompatibly; JSON gains optional fields only.

**PMI read output changes.** `pmi::read`, `quiddity pmi read` and `quiddity.pmi.read` give
different output for some files than 0.7.0 did: a dimension with one unnamed value item is read
(#453), a tolerance on an empty product-definitional shape aspect is read on the whole part
(#454), items state the STEP instances they were read from (#455), a file with PMI but no
solid or shell is read without geometry (#457), and notes in pre-release Specify files' old
file-order layout are no longer attached to faces (#439). The reader binding is now
`haecceity-pmi-read/20` (was /19), so a PMI JSON document read by 0.7.0 is refused by
`pmi check` and `pmi write` against 0.7.1 ("binding.reader"): read the file again.

### Added

- PMI from a STEP file with no solid or shell: `quiddity pmi read`, `quiddity pmi check` and the
  Python PMI reader read the parts through `step::read_pmi_part_definitions`, which gives a
  file with a solid exactly `read_part_definitions`'s parts, and a file with no solid or shell
  that carries semantic PMI its parts without geometry (`PartDefinition::has_geometry` false).
  Their PMI is read with values, tolerances and datum labels, every feature naming no item, and
  a `fact` finding: "the part has no solid or shell: its PMI is read without geometry, and no
  item identifies a face or edge". `PartPmi::validate` accepts a feature with no items; `pmi
  write` refuses one ("a feature with no items identifies no face, edge or geometry of the part,
  and cannot be written"), so such a file's PMI cannot be written back (#457).

- `dimensioning::Input::owned_elsewhere`: faces whose plane the caller's own planner locates. A
  shoulder level with any of them is not located; `plan` reports it as conveyed ("deferred: owned
  by the caller's planner"). Empty by default and in JSON without the field, which plans as
  before (#463).
- `dimensioning::Input::from_recognition_with(part, &recognition, datums, policy)`: the
  dimensioning input built from the `correspondence::recognise` result the caller already holds,
  equal to `Input::from_recognition`'s, without recognising the part a second time (#462).
- The dimensioning plan states a hole's mouth chamfer (a cone at its opening below the
  countersink ratio): `mouth_chamfer.size` (radial, mm) and `mouth_chamfer.angle` (degrees, to
  the surface the hole opens on) size details on the hole, `far_mouth_chamfer.*` at a through
  hole's far end, each naming its cone faces. No new `Kind` (#464).
- `features::levels::risers_with_faces` and `features::outer_profile::planar_outer_profile` are
  public: each riser with the faces it was read from (`RiserWithFaces`), and one planar face's
  outer profile as lines and arcs (#423).
- `FaceLevelOptions::drafted_levels_max_deg`: face levels also return drafted faces (planes
  inclined to the height axis up to that many degrees whose faces span more than the level band),
  each flagged with a `LevelDraft` giving its angle and the lowest and highest heights it spans.
  Off by default, so flat levels and the dimensioning planner are unchanged (#424).
- `quiddity validate <file.step>`, `quiddity.validate(step)` and `quiddity::file_api::validate`: a STEP file's instances
  checked against the AP242 EXPRESS schema (`express::Edition::validate_document`, against the
  file's edition when haecceity has its table, else edition 4, with a `note` saying so) and the
  rules `express_rules::check_all` evaluates (for an edition 1 file, only those edition 1
  declares), printed as JSON with each violation's instance,
  entity, kind, attribute, rule and detail. Exits 1 when there are violations. Not a full
  conformance check; [docs/validate.md](docs/validate.md) lists what is and is not checked
  (#456).
- `haecceity::hlr::drawn_faces` is public: the faces a hidden-line view draws (#428).
- `json::presentation::read_with_form`: a file's presentation read back with polyline roles and
  text placements recovered by form, as the fallback behind the file's own annotation
  placeholders: a graphic whose strokes equal (within 1e-6 of the file's length unit) the graphic
  this layout generates for the file's own semantic PMI takes its roles, and its text placements
  where no placeholder gives them. Matches only output of the same layout version and options;
  plain `read` is unchanged (#440).
- Read PMI states the STEP instance(s) each dimension, tolerance, datum and datum target was
  read from (the `#n` of its `dimensional_size`/`dimensional_location`, `geometric_tolerance`,
  `datum`, `placed_datum_target_feature`): `PartIdentifiers.instances` (`pmi::ItemInstances`)
  in Rust, an optional `"instances": [n, …]` on those items in `haecceity.pmi/1` (also through
  `quiddity.pmi.read`) and `Semantic.instances`, and an optional per-part `"instances"` table
  beside `"pmi"` in `quiddity pmi read`'s document (`DocumentPart.instances`). Read-only
  provenance: not part of an item's identity or content id, ignored on write (the written file
  is the same with or without it), not compared by `DocumentPart`'s `==`, absent on items a
  caller builds (#455).
- `haecceity::json::without_instances`, `quiddity::pmi_json::without_instances` and
  `quiddity.pmi.without_instances`: a document without these `"instances"` fields (and nothing
  else), for comparing a document read back after a write with the one written (#455).

### Changed

- A file with no solid or shell that carries semantic PMI is refused by the geometry reads
  (`StepFile::read`, `read_part_definitions` and the commands on them) with
  `StepError::Incomplete`: "no solid or shell with faces; the file carries PMI (N items), which
  \`pmi read\` can read without geometry", N counting its dimensions, geometric tolerances and
  datums. A file with neither keeps "no solid or shell with faces" (#457).
- PMI JSON read back after a write now differs from the written document in the read-only
  `"instances"` fields above, since the written file states its own instance numbers. Compare
  the two with `without_instances` (Rust `haecceity::json` / `quiddity::pmi_json`, Python
  `quiddity.pmi`) applied to both (#455).
- A `description_attribute` describing only removed items is now deleted with them, whoever
  wrote it and whatever its text (`removal::plan`, Replace, Remove); one that also refers to a
  kept item still blocks. This fixes Replace and Remove refused with "description_attribute
  (other) references removed" on files whose items carry Specify's caller attribute
  (`specify-pmi:caller-attribute:v1`, e.g. editor-saved files). The `specify-core:written:v1`
  special case is gone.
- Two-component norms and three-component dot products in `haecceity` use fixed-size arrays
  for their partial sums, reducing heap allocations during hole pattern recognition.
- A NURBS surface's inversion without a hint finds its seed grid point by searching the grid's
  blocks nearest first and stopping at a block farther than the best point so far, instead of
  measuring every grid point. The seed is the same point the full scan chose, ties included
  (#478).
- `quiddity::pmi_json::READER` is `haecceity-pmi-read/20` (see the note above);
  `pmi_json::check_against` refuses a document read by /19.
- One text height per part (#430). Generated feature control frames and datum flags are drawn
  at the part's text height, like every other callout (ISO 3098); they were 5/6 of it, and are
  now 20% larger. A long callout (a thread callout, a knurl note) is no longer shrunk to fit 32%
  of the part's extent; it keeps the part's text height and the placement search finds it room.
  If such a one-line knurl or thread callout or note would be wider than that 32%, it is broken
  after each "; ", the semicolon ending its line; those lines do not make it a paragraph.
  Exceptions: a paragraph of three or more lines (a long note, or a surface symbol with three
  or more parameter lines) still shrinks that way; a datum target's label and circle stay at 5/6
  of the height, since larger circles stand too far from their targets on NIST CTC-02; and a
  dimension's text still shrinks to fit between its extension lines.
- Slot and pocket discovery no longer measure the same wall prism twice: a recognition run
  answers each bit-identical `prism_is_empty` question once and reuses the answer. Results are
  unchanged (#477).
- The section-passage search no longer measures the same material probe more than once in a
  run: a run answers each bit-identical `material_at_most` question once, and the evidence
  projection searches on the run's context, so it reuses those answers. On the hexagonal-passage
  and straight-and-obround-slot fixtures the evidenced recognition measures 3 and 12 probes
  instead of 12 and 48. Results are unchanged (#474).

### Removed

- Notes in a file are attached to faces only by links the file states; the old file-order
  layout of pre-release Specify files is no longer read, so such a note stays on the part, with
  no faces and no callouts (#439).

### Fixed

- `correspond`: where every anchor lies on one line and nothing off it fixes the turn about it,
  the turn giving the motion nearest the identity is taken, not whatever turn the solve's tie
  gave (a half turn for a block), and the alignment is `axisymmetric` only when both revisions
  are bodies of revolution about the line. Changes output: on a block whose anchors lie on one
  line (`revisions/block_end_rounded`), `axisymmetric` false, no `axis`, the identity, and the
  four side faces adapted one to one instead of ambiguous; on a turned part with one changed
  off-axis hole, `axisymmetric` false; on turned parts (`revisions/shaft_chamfered`, Gramel
  GRM-03 and GRM-05) only `alignment.rotation` and `translation`, now the turn nearest the
  identity (the placement applied) rather than an arbitrary one (#466).
- A semicolon-broken feature note placed without a face site: its box holds every line (#469).
- `pmi::write` and the JSON writer hold a file kept in AP242 edition 1 to the rules edition 1
  declares, as `quiddity validate` does: the transcribed edition-4 rules run against it only
  when edition 1 declares that label on that entity, so `item_identified_representation_usage`
  UR1 and UR2 (among others edition 1 lacks) neither refuse its write nor appear in
  `preexisting_rule_violations`. The INVERSE rule (`datum_reference_compartment.owner`) and the
  global rule, which edition 1 also declares, still apply. A file written or upgraded as edition 4 is checked as before.
  New `express_rules::check_edition(doc, edition)` is that filter over `check_all` (#459).
- `correspond` aligns a revision changed nearly everywhere from what survived the change: the
  axis lines of cylinders, cones and tori with unchanged radii, planes with neighbours of the
  same kinds, and a hole pattern's axis line, besides the unchanged faces and features (#427).
  A plate made thicker, saved turned top for bottom or a half turn, now pairs every face and
  feature right; before it was matched unaligned, in the identity frame, and swapped holes and
  side faces.
- `correspond` pairs a face whose surface is unchanged but whose trim shrank where a new face
  now borders it, as adapted with its area and adjacency changes: a turned shaft's end plane,
  rimmed by a new end chamfer, was `orphaned` in every orientation (#434).
- `pmi::write` and the JSON writer give each semantic item's callout an annotation placeholder
  whose `line_spacing` is the drawn text height, datums included, so that an importer that redraws
  PMI from it (such as Solid Edge 2026) can size the text to the part instead of using its own
  default; not yet checked in Solid Edge (see Known issues) (#416). AP242
  edition 1 files, which have no placeholders, are written as before. A presentation read
  from a file's bare placeholder (position and line spacing only) asks for no placement.
- The JSON writer names a user-attribute set's representation `''` (UDA practice §7.1–§7.3,
  PMI practice §7.4.2) and carries `haecceity.pmi/1 attribute` as its description
  (`description_attribute`) instead of its name, which NIST's STEP File Analyzer rejected for
  'semantic text' ("Invalid 'representation.name' attribute"). Files written with the old name
  read the same (#436).
- `pmi::read` reads a dimension whose representation holds exactly one unnamed value item, and
  no item named 'nominal value', with that value as its nominal; the nonconformance finding
  stays, worded as read. Two or more unnamed values still leave the dimension unread (#453).
- `pmi::read` reads a geometric tolerance stated on a plain, product-definitional shape aspect
  of the part that identifies no geometry and has no shape aspect relationship or size
  dimension as on the whole part (`ToleranceTarget::WholePart`), with a nonconformance finding: the file should state it
  on the `product_definition_shape` (§6.3). It was not read ("the toleranced feature was not
  read"). NIST FTC-06's surface profile #348 and STC-08's #234 are read this way; a tolerance on
  any other empty shape aspect is still not read (#454). The file cannot show whether an aspect
  was meant for the whole part or lost its geometry link through an export fault, so an aspect
  that lost its link is read the same way, on the whole part; the finding marks every such read.
- haecceity's volume probes leave out a solid's faces that lie clear of an all-planar probe,
  though inside its axis-aligned box. Bores below an inclined pocket's floor no longer put the
  section-recess probes of the pocket and of the slab under its floor on the adaptive rule: the
  answers are unchanged, and those probes retire 7 to 10 times fewer instructions (#470).
- The section-passage search refuses a line-walled ring with a wall facing out of its section
  before probing it, since that wall's material lies inside the probe. A block's outer faces
  formed such rings, and probing them integrated the whole block: with 16 bores through the
  block below an inclined pocket, recognition took 162 G instructions retired and now takes
  1.2 G, with the same output (#474).
- haecceity's volume probes slice an all-planar prism probe whose run lies off every axis
  across its own run instead of across a world axis. A 19-sided through-cut under a generic
  rigid motion, proved in caller coordinates, took 158 times the base pose's integration lines
  and now takes 3.3 times: `prismatic_through_cuts::discover` on it retires 107 M instructions
  instead of 1,828 M. The answers are unchanged, and no floating-point output moved: CLI
  features and evidence JSON are byte-identical on every test fixture and every corpus file
  under 800 kB, and the snapshots are unchanged (#476).

### Known issues

- The annotation placeholders written for #416 have not yet been checked in Solid Edge: whether
  Solid Edge 2026 now draws imported PMI at the part's text size is untested (#416).
- A callout stacked above a note broken at its semicolons is placed straight out from its point,
  so its leader can cross the note's lines: on the GRM-03 thumbwheel drive screw with its
  knurl and ⌀4 h6 specified, the ⌀4 h6 leader crosses both lines of the broken knurl
  note, and in the isometric view ⌀4 h6 sits tight on "⌀10". Unbroken, the leader crossed the
  note's one line (#430).
- When nothing survives a revision (no three unchanged or surviving anchors agree),
  `correspond` still matches unaligned, by position in the identity frame: right only if the
  new revision was not turned, and nothing checks that (#427).
- A symmetric part that changed takes the symmetric copy nearest the identity, and reports
  `alignment.symmetric` but no `alternatives`, which are listed for unchanged parts only (#427).

## 0.7.0 (2026-12-02)

0.7.0 moves the work that Specify and Draftwright used to do for themselves into quiddity, so
both get the same answer from one place: `dimensioning::plan` decides which sizes and locations
a part needs, `pmi::write` and `json::presentation::generated` lay out PMI with one engine, and
`correspond` gives a verdict on a revision. This entry is written for someone coming from 0.6.0;
the release candidates' own entries follow below it. The code is 0.7.0-rc.9's, unchanged.

### Added

- **One dimensioning planner.** `dimensioning::plan` states each feature's sizes and locates it
  once per direction, from a datum or the part's origin. It never locates from the bounding box:
  where a bound has no flat face, it measures from the curved end face at its tangent. With no
  datum along an axis, lengths start from a flat end face in preference to a curved one. It covers
  holes and their steps at either end (counterbores, spotfaces, far steps, lips) with threads and
  drill depths, each depth measured from the surface the hole opens on; patterns and their
  pitches; step levels and risers; planes inclined to an axis; curved ends located at their
  tangent; and locations the caller states, for example from the file's own PMI. Faces inclined
  by up to `Policy::draft_angle_max_deg` are treated as draft, not located; the caller sets the
  limit by process (0° for machined, printed and sheet-metal parts, 5° for moulded and cast).
  Unset, it is 5°.
- **Written PMI that other software reads.** Written PMI follows CAx-IF PMI 4.1, checked with
  NIST's STEP File Analyzer, and Solid Edge 2026 imports it. Datums and datum targets are written
  with their ISO 5459 symbols; a location can be measured from a datum; Replace removes a source
  callout whole; the written "PMI callouts" view has a camera looking from the front-top-right,
  the side its notes face. New for callers: `pmi::target_faces` and `pmi::datum_frames`.
- **Saving a part again keeps its views.** New callouts go into the part's existing "PMI callouts"
  view, never a numbered copy, and a view a save empties is removed. Python's `quiddity.pmi.write`
  adds no "As Drawn" view per save, draws an item once when the file already shows it, and
  redraws a datum whose letter changed.
- **One PMI layout.** A preview and a saved file place callouts, dimensions and notes identically,
  within 1e-6 mm, in mm and inch parts. Extension lines are kept clear and callouts stand at a
  hole's mouth. Layout choices don't depend on rounding noise, and quiddity's written test files
  are byte-identical on macOS, Linux and wasm32. `generated_around` lays out new items around
  ones already placed.
- **A verdict on a revision.** `correspond` says `unchanged`, `symmetric` or `changed`. For a
  symmetric part it lists the other motions that fit equally well. It reports replaced holes and
  patterns, and chamfers that carry on round new fillets, and records which quiddity made each set
  of fingerprints. A part corresponded with itself is "unchanged", even with near-coincident faces.
- **Facts callers used to work out for themselves:** face levels and risers; an ISO 286 class
  reader; where each recognised feature sits on its part; cylinder mates and planar contacts
  across an assembly; datum candidates; `measure::between`; and the hole, slot and envelope facts
  Specify used to compute itself (#384).
- **Meshing.** `Part::mesh` and `Part::triangulate` give the same mesh on wasm32 and native on the
  parts compared for #392. Far fewer triangles face into the solid: on cgb243, one remains at
  0.194 mm deflection and none at 0.1 mm. `Part::mesh_deviation` measures how far a mesh strays
  from its face.
- **One part of an assembly.** Python's `recognise`, `fingerprints`, `evidence`, `anchor`,
  `anchors` and `correspond` take `part=`, and the command line takes `--part N`; each reads that
  part in its own frame, as Specify does.
- **Speed.** Hole-pattern recognition is fast on plates with hundreds of equal holes.

### Breaking (Rust API)

- Public structs and enums are `#[non_exhaustive]`; build them with the new constructors or
  `Default`, and give a `match` on their enums a `_` arm.
- `correspond` and `correspond_with` return `CorrespondError`, not a `String` error.
- `dimensioning::Kind::Location` takes a `direction` instead of an `axis` index.
- `dimensioning::Policy` gains `draft_angle_max_deg`; `Input.inclined` includes draft faces.
- `part_input` and `published_records` are no longer public.

### Breaking (Python)

- Every function returns Python objects, not JSON text: drop the `json.loads`.
- `correspond(old, new)` also takes fingerprints.
- Every refusal raises `QuiddityError`, a `ValueError` with a `code`; `quiddity.pmi` raises
  `PmiError`.

Recognition JSON stays schema `/6`; the new fields are additions. `correspond` reads fingerprints
`/4` as well as `/5`.

### Known issues

- Solid Edge redraws recognised PMI at its own text size, which swamps a small part: quiddity
  writes no annotation placeholders (#416, planned for 0.7.1).
- Solid Edge keeps our datums and location dimensions as named items in its "Symbolic PMI Group",
  while tolerances and sizes become its own objects. A tolerance citing a datum set up by a single
  target is shown from our graphics only.
- NIST's STEP File Analyzer still warns that a callout is not in a saved view (#397).
- Computed values are written unrounded, to full precision; how values are rounded is to be
  decided for 0.8 (#252).
- Dimensions between drafted faces can be drawn metres outside the part.
- In Solid Edge, line, area and curve datum targets appear as an unnamed "Datum Point".
- A location measured from a datum is valid in the schema and Solid Edge reads it, but other
  software has not been tested with it.
- On faces that meshing never settles, meshing still costs more than 0.6.0: 1.19× and 1.55× on
  the two reporter files (median wall-clock, Linux x86_64), about 1.4× by instructions. The rest
  is planned for 0.7.1 (#419).
- A quad lying exactly on the 1e-7 cocircular threshold can still mesh differently on wasm32 and
  native; CI does not yet compare the two (#413).
- In an isometric view, callouts in different planes can overlap; holes on one axis keep their
  callouts at the middle of the face; a datum-target symbol may lie across the part's outline.
- #408: three presentation sign tests could still decide on rounding noise on tilted or
  symmetric parts. #410: some triangles still face inward on open-shell parts. #411: on Windows,
  building the CLI with ThinLTO overflows rustc's stack.

## 0.7.0 release candidates

The candidates' own entries, newest first, kept as history. Each lists what it changed from the
candidate before.

### 0.7.0-rc.9 (2026-12-01)

#### Fixed

- For #409: meshing a face that refinement cannot settle (it runs all 40 rounds) costs much
  less again. Each round read every triangle's tie-breaking from scratch, the inside triangles
  twice and every side's neighbour; it now reads them in one pass, keeps each side's tie test
  while its four vertices stay the same, and looks a neighbour up only where a tie is flipped.
  Refinement also judges only the triangles it has not settled, without a per-round set of the
  edges it splits, and evaluates the surface at a boundary side's middle once, only when the
  side's sag is needed. Meshes are unchanged, every vertex and triangle in the same order. On
  the reporter's twisted B-spline ribbon and 256-shell housing, meshing took 2.0× and 2.15×
  0.6.0's instructions in rc.8; it now takes 1.34× and 1.37×.
- For #418: saving a part again no longer piles up saved views. `pmi::write` in Add mode puts the
  new callouts in the part's existing written "PMI callouts" view (the one with its own camera)
  instead of a new "PMI callouts (2)", "(3)", …, and removes a written "PMI callouts" view left
  holding only its camera (as Specify's change-then-add leaves one), as Replace already did. The
  JSON writer (`json::write`, Python `quiddity.pmi.write`) replaces the "As Drawn" view it made for
  a kept callout, under the same name, instead of adding another one each time; it no longer
  draws a second graphic for an item whose own graphic it keeps (a general-notes block only
  partly kept is drawn again whole, and the old block goes); and it puts what it draws in the
  existing written "PMI callouts" view.
- For #417: the written "PMI callouts" view looks at the part from the front-top-right
  isometric (eye at +X -Y +Z, +Z up) instead of from +X +Y +Z, which Solid Edge shows as the
  back: its general notes no longer read mirrored. The view now looks from the side the Notes
  view faces.

### 0.7.0-rc.8 (2026-12-01)

#### Added

- `json::presentation::generated_around(semantic, part, placed) -> Result<Arranged>`
  (`presentation` feature): `semantic`'s items laid out with `placed`'s callouts, dimension and
  extension lines and notes as fixed obstacles that never move; returns only the new items'
  presentation (`Arranged::presentation`) and a warning for each callout no clear spot was found
  for, placed at the best one available (`Arranged::warnings`), never silently over a fixed
  graphic. `generated(s, p)` equals `generated_around(s, p, &Presentation::default())`'s
  presentation. For a live preview that adds unsaved suggestions around what Save writes. See
  `docs/pmi-json.md`.

#### Changed

- PMI presentation has one layout (#348): `json::presentation::generated` now places every
  graphic as `pmi::write` writes it (callouts, linear dimensions, the notes block), to a
  micrometre for the same items written into the bare part in millimetres. Its placements change
  (the per-view packing it had is gone); a caller previewing what Save writes calls it with the
  items it writes, and places anything it shows but does not write separately.
- PMI presentation layout (#403), in both: each linear dimension's extension lines are kept
  clear of callouts in their plane; a feature's size, thread, knurl and controls are one stack
  (a pattern's size and frame together); a hole's callouts stand at its mouth, end-on, read
  from outside it (holes sharing one axis line keep their face sites); stacked rows each keep a
  leader without crossing the others; callout anchors and frames' tips come from the B-rep.
  Written files' placements change accordingly; no item or link changes.
- PMI presentation layout: callouts keep clear of the part's projected outline (its edges and
  its cylinders', cones' and spheres' silhouettes) in their plane's view, read from a side the
  part does not hide, and a shaft's end-on callouts read from its free end. Layout cost stays
  within about twice rc.7's (instructions retired).
- PMI presentation layout: a linear dimension's extension lines are kept clear as far as its
  rungs may reach, and no callout's leader runs along one (the mounting plate's ⌀28 H11 beside
  the 50's). A datum target's symbol stands beside its point again, at the nearest spot clear of
  the other graphics (straight out, or a column aside), not far off with a leader across the
  part; target symbols are kept apart from each other in every view.
- `pmi::write`: `presentation_warnings` can now carry "no spot clear of the part and the other
  graphics; placed at the best available" warnings, one per callout the layout found no clear
  spot for.

#### Fixed

- Correspondence of a part with itself is "unchanged" with every face carried to itself, even
  when two faces are near-coincident (two one-face shells 0.1 µm apart came back "changed"
  with both ambiguous): faces whose fingerprints are bit-identical and unique both ways are
  paired first, when the motion leaves the part in place.

- `Part::mesh` on faces that refinement stops short of the deflections (`FaceMesh::converged`
  false) is back to 0.6.0's cost: since rc.4 such a face asked to divide every boundary chord a
  folded triangle stood on, and was meshed again once per kept sample, up to six rounds (68
  meshes of one twisted B-spline ribbon, 75 times 0.6.0's instructions). A face is now meshed
  again once per round however many samples it keeps, and an unconverged face keeps none (its
  folds are where refinement stopped, not on its boundary).

- PMI presentation layout no longer makes choices on rounding noise (#406: Linux and macOS
  wrote different files): faces of one size (a pattern's holes), part extents and dimension
  lengths order by a quantized length, then index; a hole's rim point on its face's seam counts
  either side of it; an axis's own direction is never taken as across it; witness pairs and rim
  reaches compare with a relative margin; two planes or sides of alike reach (a symmetric
  pattern's frame) keep their listed order within a millionth of the part, in any unit (an
  inch file's write and its millimetre preview had chosen different planes for NIST CTC-05's
  pattern frames). A callout's plane is built on its face's normal without the last bits a
  platform's sin and cos leave on it (normal components in steps of 2^-32), and the
  presentation's own trigonometry (symbols, rings, silhouettes) uses `libm`. The written files
  are now the same bytes on macOS, Linux x86_64 and wasm32. Written placements change in
  their last digits (most writer fixtures re-exported).
- `json::presentation::generated`: the general-notes block's id is `generated:general-notes`
  again (rc.8 had made it its first requirement's id), and graphics are named by their notation
  again ("C", not the written callout's "Datum C"), as in rc.7.

- `pmi::write` Replace (#407): a source callout goes whole or stays whole. One the
  replacement takes a part of (NIST CTC-02's note `Text.1`, its placeholder occurrence, the
  anchor and leader) is removed with its plane, occurrences, geometry, associations and
  draughting-model entry; it was kept without that part, and Solid Edge drew it as a fan of
  lines from the model origin. `removal`: a `draughting_callout` is no longer rewritten
  without a removed member (it joins the removal). NIST CTC-02, FTC-06 and STC-10 rewrites
  keep 1, 1 and 6 fewer source callouts.
- The written "PMI callouts" draughting model has a camera (an isometric from +X +Y +Z, +Z
  up, framing the part), so it is a saved view and opens the right way up (Solid Edge opened
  it from below, text mirrored). A rewrite removes the previous model with its camera.

#### Known limits

- Callouts in different annotation planes are kept apart only in their own planes' views: in
  an isometric view two of them can overlap (the mounting plate's 76 dimension and datum B).
- Holes on one axis line (a shaft's two ends) keep their callouts at their face sites, inside
  the part, and those are not kept clear of its outline.
- A datum target's symbol stands beside its point, so in its plane's view it may lie across
  the part's outline, and its plane may be read from a side the part hides: NIST CTC-02's A1,
  A2, A3, B1, B2, B3, B4 and C1 (A1, B1 and B3 lie inside the casting's cavity, hidden from
  every principal direction). Their symbols are not moved off their surfaces' planes.

### 0.7.0-rc.7 (2026-11-30)

#### Changed

- `dimensioning`: with no datum fixing an axis, the automatic origin (`Origin::Automatic`, and a
  named `Origin::Datum` that does not resolve) is the minimum end when a principal plane lies on
  it (unchanged); else the maximum end when a principal plane lies there; else, with neither end
  flat, the minimum end as before (its curved face(s) at the tangent station). A turned part
  with a curved minimum end and a flat maximum end now measures its lengths from the flat end:
  cadgenbench cgb203 z states 90.000 from plane 148 to plane 145 instead of 44.009 from the
  curved end at its tangent (overall 134.009 unchanged). In the corpus this changes cgb203 z,
  cgb245 y and z, and NIST CTC-04 z (planner parity re-recorded for cgb203 and CTC-04).
  `Origin::Minimum`/`Maximum` are unchanged. No API change.
- PMI presentation (generated and written): a size on a pattern or multiple-elements group
  now carries its count, "4× ⌀5.5 H11" (a group of patterns counts all their elements).
  Callers must not add their own count to sizes. Control frames are never counted.
- PMI presentation: an external thread's callout no longer uses the depth symbol ↧; a minimum
  full thread reads "; 20 MIN FULL THREAD" (Draftwright's form) and a stated thread length
  "; 20 THREAD LENGTH". Internal threads are unchanged.
- PMI presentation: a turned knurl gets a leader callout, "⌀10 AFTER KNURL; STRAIGHT KNURL P1",
  linked to its `turned_knurl` (#401).

#### Fixed

- PMI presentation placement (#403, the one-rule faults):
  - A control frame stacks on the same plane as its size, keyed by faces. The mounting plate's
    4× position frame no longer sits edge-on on a −Y plane.
  - Callout text reads from outside the part: a callout whose plane normal points to −X/−Z is
    turned to face +X/+Z.
  - Callouts on a shaft or spigot stand side by side outside the feature instead of in the
    material.
  - `presentation::generated` lays callouts out in an order that does not depend on the input
    order (items sorted by their faces, then text).
  - Not changed in this release (layout rework, sized in #403): callouts anchored at
    mid-thickness instead of at a hole's mouth; extension lines that cross callouts; one
    layout engine shared by `generated` and `pmi::write`.

### 0.7.0-rc.6 (2026-11-30)

#### Added

- `haecceity::pmi::target_faces(part, pmi)` (for specify-pmi#317): for each target of each
  datum, the part faces it lies on, keyed by datum, label, target id and number. `Stated` when
  the file's own link names faces (an area or curve target's feature, else the target's
  `feature_for_datum_target_relationship`); otherwise measured from the target's placement
  origin within `TARGET_ON_FACE_TOLERANCE` (1e-6) of the part's bounding diagonal: `Measured`
  (one face), `Ambiguous` (an edge or vertex: all candidates) or `None` (no placement, or on no
  face). Only the origin is used, not the target's size or axis. NIST CTC-02's point targets,
  which sit on isolated points, now give A1–A3 → face 411, B1–B4 → 4, 19, 6, 13 and C1 → 18.
- `haecceity::pmi::datum_frames(part, pmi)` (for specify-pmi#317): for each datum system
  that cites a datum with targets, the datum reference frame in precedence order. A datum with
  targets and no feature gets a simulated plane (point, outward normal from its faces) labelled
  with its `Basis` (three or more coplanar targets; perpendicular to higher datums through the
  targets; centre plane from opposed targets (equalizing); a single area target's flat face), or
  `NotDetermined` with a reason (too few, collinear, non-coplanar/stepped, not symmetric,
  movable, would define an axis, no face, common datum, higher datum without a plane); never a
  best fit. Datums with a feature are `FromFeature` (their faces, and a plane only when those
  are flat and coplanar). Findings report draft (face inclined to its simulated plane) and a
  target axis that disagrees with its face. Tolerances `FRAME_LINEAR_TOLERANCE` (1e-5 of the
  bounding diagonal) and `FRAME_ANGLE_TOLERANCE` (1e-4 rad). NIST CTC-02: A z = −330, B the
  centre plane x = 0 (2° draft reported), C y = 9.778, K y = 812. Rules and source grades in
  `docs/step-ap242.md`, "Datum reference frames from datum targets".
- `dimensioning::Datum.plane` (`DatumPlane { at, normal, body }`, optional, absent in older JSON;
  `Datum::with_plane`, `Datum::plane_feature`): a datum given by its plane rather than faces,
  such as one set by datum targets with no face on its plane (CTC-02's centre plane B). A stated
  plane wins over the faces: a principal normal gives that axis's origin, another normal the
  origin of the inclined line parallel to it. The origin is a `datum:<label>` support at the
  plane, carrying the datum's faces for attachment and their solid when they share one
  (`Input::location_direction` reads it too), so locations read
  `dim:datum:<label>/to/<to>/<axis>`. Face-given datums plan as before. For specify-pmi#317.
- `pmi::write` draws a datum target symbol for every datum target it writes: the ISO 5459 /
  ASME Y14.5 circle divided horizontally, the label (`A1`) below and an area target's size
  (`⌀85`, `5×3`) above, with a leader to the target and, for a point target, its cross at the
  point. Each is a tessellated callout whose set is named 'datum target' (CAx-IF PMI 4.1 §8.4
  Table 18), in its own annotation plane, linked to its target by a
  `draughting_model_item_association` (§7.3), so tools that import only PMI with a callout (Solid
  Edge) see the targets. A datum established only by targets gets no separate datum symbol, as in
  NIST's CTC-02: §7.3 links presentation to datum features and targets, not to a datum. Semantic
  output and existing callouts are unchanged; the symbols are placed after them.
  `presentation::datum_target` and `presentation::gdt::cad_datum_target` give the symbol's
  geometry. For #395.
- The datum target symbol also draws the target on its surface, as a second coplanar
  occurrence of the callout (§8.3.1): a point target's cross, a circle's or rectangle's outline
  with section lines (ASME Y14.5M-1994 area target), a circular curve's outline. For #395.
- `pmi::Feature::Datum(DatumId)` (for specify-pmi#317): a location dimension's end may be a
  datum itself, such as a centre plane its targets set up (CTC-02's B, x = 0), rather than the
  datum's faces. The writer makes the `dimensional_location`'s relating (or related)
  `shape_aspect` the `datum` entity (a `datum` is a `shape_aspect`; CAx-IF PMI 4.1 §5.1.1 takes
  any shape aspect as an end), reusing the file's datum in Add; the reader reads such a
  location back to the same model, and the JSON forms carry it as `{"datum": <id>}`. Model
  validation refuses it anywhere but a location's `from`/`to` (not both). A callout measures
  from the datum's plane where `datum_frames` determines one (in Add, the file's datum), along
  that plane's normal only; a nominal that is not the distance along the normal gets no measured
  callout and a `presentation_warnings` entry, rather than being measured along another axis.
  Otherwise it measures from what the datum rests on. Misusing it is refused as "a datum can
  only be a location's end". Feature-origin locations are written as before.

#### Changed

- PMI write, add mode (for specify-pmi#317): a planned datum whose label the file sets up by
  datum targets is resolved to the file's datum when the planned datum feature is exactly the
  union of the faces `target_faces` gives for its targets (`Stated` or `Measured`; `Ambiguous`
  and `None` targets add nothing, and at least one face must be found). New frames cite the
  file's datum; its targets, their relationships and presentation stay as written, and no datum
  feature is made on those faces. A datum with both a feature and targets (FTC-10's K, L)
  matches on its feature, now also when that feature is a group (compared on its members'
  faces). Any other mismatch is refused as before, and for a datum set up by targets the
  refusal names the targets' faces and the planned ones.

#### Fixed

- NIST SFA conformance of written PMI (CAx-IF PMI 4.1), for #395:
  - every datum target has its `property_definition`, an area or curve target too (§6.6.1,
    §6.6.2);
  - an area target on a face another feature also uses owns the face's usage, so its
    geometry is identified with the target as definition (§6.6.2 Figure 44); features on that
    face (a tolerance's, placed targets' supports) stay their own shape aspects, composed of
    the target, and the reader reads that composition;
  - Add cites a kept `datum_system` equal to the frame it needs instead of writing a second
    (§6.9.7);
  - Add to a file presented only by polylines writes its callouts as
    `annotation_curve_occurrence` polylines, not tessellated (§8.3).
- PMI verification (`pmi::verify`, `write::differences`) takes a direction ratio or coordinate
  of `-0` as `0`: Specify's Save on NIST FTC-10 was refused because the reader derives the hole axis on
  faces 238/239 as (-0, 1, 0) while Specify states (0, 1, 0), so the planned derived axis read
  back as "not written".

### 0.7.0-rc.5 (2026-11-30)

#### Fixed

- Hole-pattern recognition is fast on plates with hundreds of equal holes: bolt-circle
  search kept its seen circles in a list scanned once per hole triple, and now keeps them in a
  hash set and skips slow exact arithmetic where it cannot change the answer (Specify's
  500-hole plate: 11.5 min to 3 s on one machine). For #391. The patterns found are unchanged.
- For #392: `Part::mesh` and `Part::triangulate` give the same mesh on wasm32 and native. Four
  points on one circle (every cell of a refined grid) are a tie, broken by insertion order rather
  than by the last bits libm leaves in the positions; triangles and vertices come out in that
  order. Native meshes change where such ties fell the other way (on the corpus, 3,252 of 6,827
  faces' triangles and 115 faces' vertices), with the same counts, convergence and refusals.
  `Part::face_anchor` takes the largest triangle, so a face's anchor can move where its mesh
  changed.

#### Tests

- For #394: haecceity's `face_moments` test binary again checks `Part::face_moments` area and
  centroid against an independent Green's-theorem integration (restored from before #378, now
  standalone: no OpenCascade capture), on every analytic face it can integrate of four committed
  NIST parts (467 of 490 faces: planes, cylinders, cones, spheres, tori, holed and seamed faces),
  within specify-core's 1e-6, with a floor on the faces checked per part.

### 0.7.0-rc.4 (2026-11-30)

#### Breaking (Rust API)

- `dimensioning::Kind::Location`'s `axis: usize` is now `direction: Point`, the unit normal of the
  planes it measures (a principal location is along `[1, 0, 0]`, `[0, 1, 0]` or `[0, 0, 1]`), so
  a location can run along an inclined plane's normal. `Kind::axis()` gives a principal
  location's axis index and `dimensioning::axis_direction(k)` the direction of axis `k`. JSON
  with the old integer `axis` still reads. Principal location ids are unchanged
  (`dim:<from>/to/<to>/<k>`); an inclined one ends in `/normal`.
- `dimensioning::Policy` gains `draft_angle_max_deg` (default 5; absent in older JSON) and is
  no longer `Eq` (it holds an `f64`).
- `dimensioning::Input.inclined` now includes draft faces, and `Input.deferred` no longer holds
  the `inclined plane` (draft) or `inclined origin` deferrals: `plan` applies the draft limit
  and adds them (see Changed). Code reading those fields directly sees different contents.

#### Added

- `correspondence::Entry` facts for callers that reword a revision diff (additive, absent when
  false or unset): on a face entry, `trimmed` (an adapted face, or a carried one where no
  alignment was found, kept its surface, placement and parameters: only its boundary changed) and
  how its surface moved, `offset` (a plane's signed move along its normal, mm), `tilt` (degrees)
  and `axis_move` (an axis's sideways move, mm), each past the tolerances `moved` uses; on a
  feature entry of an unaligned result that moved, `unaligned_position` (its position before and
  after in the parts' own frames). No existing value changes.
- `dimensioning::coincident(input, required)`: for each non-pitch location, the covered
  features (supports and pattern origins) at its target's station along its direction, keyed by
  requirement id, as Specify's `coincident:<id>` groups were computed. A function rather than a
  `Required` field, so planned output and its serialisation are unchanged.
- `dimensioning::Input::location_direction(from, to)`: the direction a stated location measures
  along, by the planner's own rule (the measured plane's normal, else the one principal axis two
  holes' offset lies along); `None` where that is undetermined, never a snap to the larger offset.
- `quiddity::placement::placements`: where each recognised record sits on its part, from exact
  geometry and topology: its cylinders' common axis line and the part axis it runs along, the
  sides of the part's box it reaches (`opens_on`, `through`), the bosses it lies in (`hosts`),
  the records of its solid on its axis (`coaxial_with`) and, for a fillet or blend, the bosses whose
  cylinder it shares an edge with (`rounds`). Replaces the position heuristics of Specify's
  revision report (`locate`); additive, no recognition output changes.
  A record with no cylinder (a notch, channel, slot) takes `part_axis`, and `axis` where it
  publishes an axis point, from the axis it publishes.
- Oriented slots (published as `slots` with vector axes) now carry `wall_faces`, `end_walls`
  and `end_lo`/`end_hi`, with the same meaning as a principal slot's; the end points lie on
  the end walls' own planes. A slot found from its end caps alone (NIST FTC-08's two short
  obround slots) now publishes its side walls as `wall_faces`. Specify no longer needs to
  derive end planes or side walls from the slot's faces. No other output changes.
- `haecceity::Part::mesh_deviation(face, &FaceMesh)`: the measured deviation of a face's mesh
  from the exact face (`MeshDeviation`: triangle samples to the surface, boundary sides to the
  trimming curves, unmatched trimming curves to the boundary), as specify-core's
  `max_deviation_mm` check measured it.
- `dimensioning::Hole.thread` (`HoleThread`, optional, absent in older JSON): the internal
  screw thread modelled in the hole's bore, from `modelled_threads` (same solid, coaxial, its
  minor diameter the bore's, overlapping the bore; each thread goes to one hole, the one it
  overlaps most): its faces, major and minor diameter, pitch, hand, starts, threaded length, and
  the depth from the hole's mouth to the thread's deep end. On the corpus, cgb243's three
  threaded bores carry it.
- `dimensioning::Hole.drill` (`Drill`, optional): a blind hole's drilling depth as a threaded
  hole states it, the bore's own length plus the mouth chamfer at its opening, with no recess
  or countersink, its start faces and ends. Published on blind holes with a counterbore,
  spotface, outer step or countersink.
- `dimensioning::Input.threaded` (optional, default empty): hole ids the caller knows are
  threaded (Specify: from the PMI's thread callouts). `Input::is_threaded`, `Input::bore_depth`.
- A threaded blind hole (`Hole.thread`, or listed in `Input.threaded`) with a `drill` keeps its
  own drilling depth: `plan` states its `bore.depth` as `drill` (Draftwright's settled rule,
  25 Nov, as draftwright's `Hole::depth_from_mouth`); only unthreaded blind holes take the depth
  from the face. No corpus plan changes.
- `dimensioning::InclinedLevel`: a step level's faces on no principal plane, each with its
  inclination (`Input.inclined_levels`).
- `quiddity::mates::cylinder_mates` and `planar_contacts`: across the placed instances of an
  assembly's parts, the cylindrical faces that share an axis and meet along it (with which side
  is a bore, and both diameters), and the flat faces that face each other in one plane with
  their exact common area (haecceity's `common_area_placed`) or the reason it could not be
  measured. Replaces the geometry in Specify's `mates.rs` (`cylinders`, `mated`, `touching`,
  `contacts_with_refusals`); the suggestions stay Specify's.
- `quiddity::datums::candidates(part, &recognition)`: the datum candidates, as facts: every
  coaxial axis group and every coplanar plane group (per body, unlike Specify) by area, the
  turned axis and its recognised seats when the part is turned (Specify's dominance test), and
  on each plane group its recess faces (slot, channel, pocket, section-recess and hole planes,
  closed slot and channel end walls, flat hole bottoms) and the faces at a slot's or channel's
  open end, found from exact geometry rather than the records' rounded levels; and
  `datums::coplanar_faces(part, face)` for a coplanar pick. Replaces the geometry in Specify's
  `rules/datums.rs` (`primary_cylinder`, `turned_axis`, `recess_planes`, `planes_by_area`,
  `coplanar_ids`) and the UI's `coplanarFaces`; the choice of A, B and C stays Specify's.
- `haecceity::measure::between(part, from, to)`: the distance from coplanar flat faces to
  parallel flat faces at one level, or to one hole's axis, from exact planes and axes, refused
  with a named `MeasureRefusal`; and the plane/axis tests (`coplanar`, `coaxial`, `same_axis`,
  with the tolerances `LEVEL`, `PARALLEL`, `RADIUS`) the datum candidates share. Replaces
  Specify's `extras.rs` `distance`/`foot`. See [docs/queries.md](docs/queries.md).
- `haecceity::measure::between_values(from, to)`: `between` on faces' stored planes and axes
  rather than a part, with the same refusals, order and tolerances (`between` now calls it), for
  callers without the part (Specify's rules, browser engine, MCP). `Plane` and `Axis` gain
  `new` and, under the `json` feature, `Deserialize`.
- Recognition facts Specify re-derived (#384; docs/recognition-6.md, "Facts callers used to
  re-derive"), all additive under schema `/6`: hole `bore_faces` (the exact bore cylinders);
  record `members` (a pattern's, chain's or group's member record ids) and `constituent_faces`
  (the evidence view's); interior void `cylinder` `{diameter, length, axis}`; slot and channel
  `wall_faces`, `end_walls` and unrounded `end_lo`/`end_hi`; and the document's `hole_sets`,
  equal holes no pattern claims, compared within quiddity's length tolerance.
- `dimensioning::FeatureSize` and `Input::sizes` (absent in older JSON): recognised feature sizes
  other than holes'. The plan states each turned step's diameter on its cylinder faces
  (`dim:turned_steps:<faces>/diameter`, Specify's general.rs turned-step rule); its
  `deferred:turned_steps:*` claim is no longer reported.
- A turned or stock envelope's own quantities: its overall extent on every axis with a plane on
  a bound (the length between its end faces), and its outer diameter across an axis whose two
  bounds are curved, stated by the turned step on that cylinder or else on the envelope
  cylinder's faces (`dim:envelope:<faces>/diameter`). The `deferred:envelope:<axis>` claims these
  state are dropped (the pin's 32, the spindle's 52, cgb203's 360 diameter).
- `dimensioning::Inclined` and `Input::inclined` (absent in older JSON): planes on no principal
  axis, grouped into lines of parallel normals at exact stations (draft faces, chamfers, fillets,
  blends and holes' own faces excluded). The plan locates every other plane of a line from its
  origin (a datum plane on it, else its lowest station), and an unpatterned hole on no principal
  axis from each principal origin and each line origin whose normal is square to its axis
  (Specify's general.rs lines/levels and locations.rs along/references/distance, without
  centroids): CTC-03's 45° holes along y and the inclined face's normal, FTC-07's and CTC-04's
  inclined holes, which had no location. Each line's origin plane (a lone inclined plane is its
  own line) is deferred as `inclined origin`, with the reason that its own position (an angle and
  an offset from the principal frame) is not planned.
- `dimensioning::Contract` and `Input::contracts` (absent in older JSON): location contracts (an
  answered `hole.location` or `hole.position`: member holes, a `Tolerance`, datum labels). The
  plan states each contract's member locations (and bolt circle diameter) from the datums it names
  by their own hole grammar (a contract naming no datums governs only its pitches and bolt
  circle, as Specify's did), before coincident consolidation, as specified requirements
  `contract:<id>`, so a General neighbour on the same station cannot swallow a Basic origin; a
  generated location of contracted members along a line the contract locates them on is
  conveyed by it. Specify's per-contract re-plans, coincident replay and `generation_covered`.
- `dimensioning::Anchor`, `DepthEnd`, and `stage`/`ends` on `Size` (a step's depth) and `Hole`
  (its bore depth): the cylinder faces of the stage a depth measures and its two ends, each at
  its exact station along the hole axis and anchored on the perpendicular planes bounding the
  stage there, else its circular rims (a drill-point shoulder), else a point on the axis derived
  from the stage's cylinders (a sloping or nonplanar entry). The far end is the stage's real
  station within the published 0.01 mm; a start with no planar surface falls back the same way
  (cgb217's 24.5 bore starts on its circular entry rim). Specify's writer recomputed these (`depth_cylinders`,
  `planar_depth_entry`, `resolve_depth_kind`).
- `dimensioning::Input::positioned` (absent in older JSON): features a position tolerance
  controls. After consolidation, a General location (not a pitch) to a hole or pattern that also
  covers unpositioned features keeps only those, its target moved to an unpositioned member on
  the same station (1e-4) when it named a positioned one; with no such member the row is kept
  (Specify's `retain_unpositioned_targets`).
- `dimensioning::Tangent` and `Support::tangent` (absent in older JSON): a curved end (`end:`)
  on a cylinder carries where the bound touches it: a point on the tangent line, the face it lies
  on, the cylinder's axis point and direction and its radius, so a writer can anchor a location
  to the tangent rather than the axis. A cylinder tilted to the bound (a drafted one: CTC-02's
  rounded x ends, about 3°) gets the point where its extreme generator crosses the bound, at or
  within a few hundredths of a millimetre of the face's own contact (#314); a cylinder whose axis
  is the bound's own meets it only at an edge and has none.
- `dimensioning::located(part, &Recognition, &PartPmi) -> Vec<Located>` (`presentation`
  feature): where a file's own PMI already locates the recognised holes, direction by direction
  (`Located { feature, direction, by }`, `by` naming the PMI dimensions or datums). A location
  dimension locates the holes on its located side and the other holes on the same line, along
  the direction its own semantic geometry measures (`presentation::linear::measurements_for_part`),
  never a principal-axis snap or a value-matching guess; an angle locates in every direction
  (`direction: None`); a datum hole is the origin across its axis where no other datum plane
  measures. Specify's feature_table.rs `Located`.
- haecceity meshing API for Specify's swap to `Part::triangulate`/`Part::mesh`:
  `cloud::thin_chordal` (an edge polyline thinned to the chordal deflection alone, for edge
  overlays), `Part::face_periods` (a face's parameter periods, including a closed freeform
  surface's, for seam cuts), and `Part::triangulate_for_deviation` (opt-in: a whole sphere as a
  latitude–longitude grid and a whole torus or cylindrical band as a regular grid, otherwise
  `triangulate`), ported from Specify's `triangulate.rs`.

#### Changed

- `dimensioning::plan` applies `Policy::draft_angle_max_deg`, not `Input::from_recognition`, so
  the same `Input` plans under either draft limit (Specify's process answer: 0° machined,
  printed or sheet metal; 5° moulded or cast) without reading the STEP again. `Input.inclined`
  now keeps every candidate inclined plane, draft faces included, each with its
  `Inclined::inclination_deg`; the new `Input.inclined_levels` keeps step-level faces on no
  principal plane with theirs. The `inclined plane` (draft) and `inclined origin` deferrals are
  added by `plan` and no longer appear in `Input.deferred`. Plans are unchanged at any given
  limit; both new fields default when absent, and an older serialised `Input` (no
  inclinations) plans as before.
- The dimensioning plan locates every interior principal plane level from its axis's origin at
  the plane's exact station (Specify's general.rs plane levels, without its centroids): the
  turned, pocket, slot, section-recess, channel and flat families' planes, plate thicknesses,
  through-step sections and planes no family claims, beside the step levels it already located.
  They are no longer deferred as `non-step plane` or `turned profile` (the families' other
  quantities stay deferred). Exceptions: planes on a bound, hole step floors, a bore floor whose
  entry is located (now also mfcad 10127's, whose entry plane is located), and Supporting
  boss caps. A plane level on a hole's axis station merges into the hole's location as before.
- The dimensioning plan's station walk (closed plane chains) also walks each stated plane location
  whatever its tolerance and each straight depth's span (Specify's `station_path`): a plane
  location determined through a depth is conveyed (general_locations_plate's counterbore floor,
  cgb202 plane 1880, FTC-07 plane 217...), and a generated depth whose entry and floor stated
  locations join is conveyed by them.
- A hole, pattern centre or plane on the axis of a round outline (a cylinder filling the part's extent
  along the location's direction) gets no location from that cylinder's tangent, which was just
  its radius: it is conveyed `on the axis:` (empty `by`). The pin's coaxial bore (5.0 on x and
  y), the spindle's bore and cross hole, flanged_spool_132, cgb203, GRM-02, GRM-03, string_post,
  threaded_connector_109 and CTC-05's centre holes, and threaded_connector_109's two planes
  through its axis (65.47 each).
- Where both bounds of an axis are one cylinder's tangents (a round bar across its axis), the
  overall extent is its diameter: the location from the face to itself is conveyed by the turned
  step's diameter on it, else by a new `envelope:<faces>` diameter (GRM-02's 8 mm).
- A riser shoulder station on no plane (a ramp's end) sits on the exact bound of the faces that
  end there, not the riser evidence's 0.001 mm position, and its support adds those faces (and a
  plane of the body at that exact station, which makes it a plane support): each station has its
  own physical faces (CTC-04's ramp 393 at x 60.016 and 130.016 no longer share one face set;
  mfcad 10224's plane 15 and 13975's plane 8 are the shoulder's face, stated once).
- Lengths below half the published 0.01 mm resolution (0.005) are coincidences: such a location
  is conveyed `zero length` (cgb243's 0.00043 between inclined planes), and a principal plane
  that close to a part bound is on the bound (cgb241's plane 21, 3 µm inside its curved end, is
  now its x origin; CTC-02's top plane 189... is its z extent's end).
- A hole's floor that its depth measures from a located entry (a bore floor, a counterbore
  floor) is reported, not dropped: its location from the origin is conveyed by that depth
  (`StepLevels::floors`, `MeasuredFloor`; mfcad 10127's plane 8.17, the pin's face 5). A plane
  that became a riser shoulder's face is in that shoulder's `covers` (mfcad 10224's plane 15).
- A plane inclined to its nearest principal direction by at most `Policy::draft_angle_max_deg`
  (5 by default) is a draft face: deferred as `inclined plane` with its inclination ("a plane
  inclined N° to the axis (a draft face) has no principal station"), both as a level and among
  `Input::inclined`, never located along its normal. Steeper planes are designed inclines and
  stay located (CTC-02's compound 10.4°, 27.7° and 30° faces, CTC-03's 45°). FTC-07's 1° and 2°
  faces and CTC-02's 2°, 3° and 5° faces are deferred; 0 locates every inclined plane.
- `dimensioning::Hole::carriers` (absent in older JSON): the faces a hole's sizes and locations
  are carried on, its support's faces without a planar floor (Specify's `bore_supports`). Hole
  locations, pitches and pattern supports use them; the hole's id and its depths keep the floor
  (CTC-05's hole 37.38 is located on 37; string_post's 17.19 on 17).

#### Fixed

- `pmi::write`: derived aspects whose explicit supplemental points are equal each get their own
  point, so GRM-03's PMI (four pairs of derived aspects on faces with equal axis points) is now
  carried whole by `brep_write`, every derived aspect with its point; it was all refused
  (`item_identified_representation_usage.UR1`).
- haecceity: a face's extent and box no longer stand proud of a neighbouring plane where its
  boundary edge lies on that plane but off the face's surface; the snap onto the surface now
  converges on the plane-surface intersection. On `nist_ctc_02` the tilted bores' top edges
  had lifted the part's +Z extreme to 40.0021 (the top is at 40), so no hole opened on the
  top.
- dimensioning: a tilted cylinder's tangent point need only lie in the face's box within
  `RESOLUTION` (0.005 mm), not 1e-4: its extreme generator meets the bound a little off the
  face's contact on its boundary edge (CTC-02's bores: 5e-4 mm above their top plane). Their
  tangents had passed only while the faces' extents stood 0.0021 mm (2.1 µm) proud.
- `Part::face_anchor`'s triangle fallback ranks areas in billionths of the largest, ties by
  index, so a face of equal triangles (pin.step's annulus) anchors at the same point on wasm32
  and native, whose last bits differ.
- haecceity's `Curve::parameter` on a closed NURBS curve finds a point just before the seam's
  far end: the seed table's nearest sample could be the seam's near end, and the Newton steps,
  clamped to the knot domain, could not cross back. They now run on across the seam and the
  parameter is taken back into the domain. planner_parity re-recorded: on cgb217 the tangent
  anchors of the radius-7.5 cylinder ends move by up to 9e-5 mm and nominals by under 1e-9 mm.
- haecceity's mesher no longer leaves triangles facing into the solid: refinement judges
  triangles by the surface's points at their corners' parameters (not by a boundary point's edge
  position, off the surface by the edge's gap); a triangle on a boundary side, thin beside it
  in parameters on an analytic surface, is not split further for a lean that side's sag alone
  explains; a triangle across a fold of a freeform parameterisation is settled; a boundary chord a
  folded triangle stands on is divided at an edge sample inside it, in both faces of the edge;
  and any triangle still facing against the surface, larger than a speck, is left out and
  counted in `FaceMesh::folded_dropped` (a closed shell's mesh is open where it was). A closed
  freeform direction's edge samples inverted onto the end of its range are inverted again from
  the other end, and a boundary side whose ends stand off the surface by the edge's own gap is
  not refused as a jump (cgb217 face 29 meshes for deviation down to 3 µm, within 0.1 mm).
  Over the 100-file corpus (`Part::mesh`, the surface point nearest each centroid, triangles
  over 1e-4 mm²), against 700a3977: faces with inward triangles 212 → 0 (14.8 mm² of inward
  triangles kept → 0); left-out folded area 0.217 → 0.240 mm² (outside threaded_connector_109's
  run-out ribbons 0.014 → 0.125 mm², most of it four cgb242 torus cusps whose chords cannot be
  divided), faces leaving any out 180 → 110; faces stopped short of the deflections 27 → 1
  (13975 face 1); refusals unchanged.

- mfcad 10127's bore floor is now measured by its depth: stage 2 locates the bore's entry plane,
  so rc.3's unlocated-entry exception no longer applies to it (cgb217's 24.5 bores keep theirs).
- When an axis's origin lies between its ends (an interior datum such as GRM-05's shoulder B)
  and no stated location joins it to either end, the plan adds one location from the origin to
  the nearer end: the overall extent alone left the origin's place along the part undetermined.
- A through hole with identical counterbores (or spotfaces, outer steps) at both mouths states
  both: recognition records one step claiming both mouths, and the plan adds the far one as
  `far_steps.N` (diameter, and depth from the far face with its own stage and ends). The record
  and its id are unchanged (Specify #169; FTC-10's four counterbored holes).
- An inclined line's origin no longer moves under a rigid motion. It was the plane at the lowest
  station along the line's sign-normalised normal, so a pose that flipped that normal rooted the
  line at its other end (Specify's oriented-slots `mixed` pose: faces 15 and 14 instead of 8
  and 9). Without a datum, the origin is now whichever end plane (lowest or highest station) has
  the smaller face ids. On 21 parity parts the root moves to the other end of its line: a
  two-plane line swaps `from`/`to` with the same value, and the interior planes of a longer
  line are measured from the new end (CTC-04 `plane:245/to/plane:271` 55.0 replaces
  `plane:358/to/plane:271` 15.967).
- A plane a stated location locates is no longer located again from the origin (D8: never a
  second location in a direction). The one generated location into a chain of stated locations
  now goes to a station none of them locates (the nearest such), where it went to the nearest
  station unless every stated location shared one reference; and a stated location along a
  principal axis or an inclined line's normal in the other sign (or parallel to it within |cos| 1e-9 of 1, about 0.003°) takes the
  planner's direction, so it joins that line's chain. With CTC-04's stated 358 to 271 along the
  normal in either sign, the plan keeps `plane:245/to/plane:358` and conveys
  `plane:245/to/plane:271` through it. Plans without stated locations are unchanged.
- More D8 (never a second location in a direction): an inclined hole's straight depth now
  states its span along the line's normal, as on a principal axis, so CTC-04's
  `plane:68.73.82.87/to/plane:393.400/normal` is conveyed by the counterbores' depth 20. On a
  part with one solid, a face of the file's surface model (on no body) agrees with the solid's
  bodies in coincident merges and station walks: CTC-02's `plane:134/to/plane:663/1` is conveyed
  by `plane:134/to/plane:336/1` and the counterbore depth, and CTC-04's location to plane 517 is
  stated once, to step 423/429. A stated overall extent now counts as the extent when an interior
  origin needs its one link to an end (GRM-05 from datum B: the file's 3-8 no longer drops 2-3).
- A generated location from a curved end's tangent (or any origin that is not a plane) now
  joins a chain of stated locations like one from a plane: the gramil spindle's stated 4-12 and
  the generated end-4 convey `dim:end:0.1:axis:1:min/to/plane:12/1` instead of locating 12 a
  second time along y.

- A lip inside a hole's step is planned as a further step of the hole, not left as a deferred
  boss whose free end the plan claimed a depth measured. LM10UU's ⌀11.2 rings standing on each
  ⌀16.4 counterbore floor round its ⌀10 bore were `deferred:bosses:12`/`16`, and their end planes
  13 and 15 were conveyed by `counterbore.depth`, which ends on neither. The hole now states
  `lips.0` (⌀11.2, 0.7 deep from the face it opens on) and `far_lips.0` (⌀11.2, 0.7 from the far
  face), and those boss deferrals go. A lip is a boss coaxial with the hole, narrower than the
  step it stands in, its free end meeting the bore inside that step; recognition is unchanged.
  The radial-fin housing's ⌀56 hub in its ⌀92 recess is now `lips.0` the same way.
- A hole floor's location is conveyed by the depths, near or far, that end on it: a far step's
  floor was credited to the near `counterbore.depth` (CTC-02's and FTC-10's far counterbores,
  STC-10, the double-mouth ties). Only a floor no depth ends on keeps the near depths.
- A step's depth ends on its real floor plane when a round or chamfer joins its wall to the
  floor: the wall's trimmed extent stops where the blend starts, so the depth fell short by the
  blend. The interrupted-fillet hub's ⌀73 counterbore is 18 deep to floor 18 (was 15, at its R3
  round); STC-10's four ⌀10 counterbores are 2.0 deep to their floors (was 1.8, at R0.2); the
  collared-floor fixture's filleted and chamfered ⌀40 counterbores are 4 deep like its plain one
  (were 3). Those floors were credited to depths that did not end on them. Recognition records
  are unchanged.
- Each step's diameter (`counterbore`, `spotface`, `outer_steps`, `far_steps`, `lips`,
  `far_lips`) names its own cylinders as its `Size::stage`, as its depth does, so a PMI writer
  can attach the two ⌀16.4 counterbores of a through hole to their own cylinders instead of the
  whole hole. The bore's diameter, and planned output, are unchanged.

#### Tests

- No Python fixtures remain: `tests/fixtures/captured/` and the last Python-captured inputs
  (classify, probes, patches) are gone; tests read the corpus and named parts and assert rules
  or specific results. One corpus change alarm (`corpus_summary`) replaces the `corpus` and
  `kernel` snapshots and `inventory_floor.json` (#386).

### 0.7.0-rc.3 (2026-11-29)

#### Added

- `dimensioning::Size::start`, `Hole::start` and `Required::start`: the faces a depth is measured
  from (the planar surface the hole opens on, with its coplanar faces in the body); empty when
  that surface is not planar. A stated depth of another value on the same feature (a file's
  depth from a counterbore floor) keeps its value and gets the plane it then starts from.

- `dimensioning::pattern_origins(&Input)`: the group support (`pattern[...]`, at its centre) of
  every established grid and bolt circle, as `plan`'s locations name it, including a pattern
  whose members a larger one takes, so a caller need not plan each pattern alone.
- `correspondence::Entry::moved`: whether a carried or adapted feature or face moved after the
  alignment, told from exact surface data (a plane's normal and offset, an axis line, an apex or
  centre), with a face that slid within its unmoved surface with its whole boundary counted as
  moved. A face that was only trimmed (a hole cut into a pocket's floor) has not moved, though
  its centroid has. Specify's `faces_moved` made this call from centroids; it can now read it.
- `correspondence::Alignment::alternative_motions`: for a symmetric part, the other rigid motions
  that fit as many anchors as the one taken, whether or not the part changed (`alternatives` is
  only made for an unchanged one). `Motion` is now `Serialize`/`Deserialize` (`rotation`,
  `translation`).
- `correspondence::Correspondence::self_fit` (`Option<bool>`, absent in older JSON): whether the motion taken lays the old part onto
  itself, its faces' surfaces compared exactly (replacing Specify's centroid `onto_itself`).
- `correspondence::Fingerprints::twins`: the pocket and section-recess records that describe one
  feature (the recess's faces are the pocket's walls; the pocket adds one planar floor meeting
  every wall), so Specify need not test this on the part itself.
- `correspondence::Correspondence::replacements`: an unpaired old hole or hole pattern and the
  new one of its family on the same axis line, assigned one to one: a pattern laid out again, a
  hole made another kind of hole (Specify's `fold`, without its radius-scaled place test).
- `correspondence::Correspondence::continuations`: old chamfers that carry on round new fillets,
  each with the new chamfer holding its faces and the new chamfers continuing it (Specify's
  `continue_chamfers`).
- `correspondence::end_chamfer_trims`: from the two parts and their correspondence, the old faces
  a new turned end chamfer only trimmed, proved on their edges in the new frame (Specify's
  `fold_end_chamfers`), so a flat the chamfer cut into is not read as moved.

#### Fixed

- The dimensioning plan states no `bore.depth` for a hole whose bottom is unknown: the bore's
  extent is not an established blind drilling depth. It is conveyed with that reason instead
  (gramel/string_post's 5.4, CTC-02's six 85.95 bores).
- A planned pattern pitch's two witness members lie on one row of the pattern: the second is the
  member aligned with the first, not the lowest-numbered member at its station, which could be
  diagonal. Nominals are unchanged.
- A blind bore's flat floor gets no step-level shoulder location when the bore's entry station is
  itself located (a bound plane, height, shoulder or step level): the depth then measures it
  (the pin's 24 mm; string_post, mfcad 10252 and holdout 118). From an unlocated entry the floor
  keeps its location (cgb217's three 24.5 bores, mfcad 10127).
- A planned plane-to-plane location between a hole's own entry and floor planes (or planes
  coplanar with them in its body), the span its near depth states, is conveyed by that depth, so
  a coplanar multi-face shoulder on a floor measured from the entry face is stated once.
- A planned step height sits on its faces' exact plane station, never a level cluster's
  station: a cluster spanning several planes gives one height per plane (FTC-09's 98/100 height
  is 48.1, not 47.625, and no longer repeated by a shoulder). Faces of a level that lie on no
  principal plane (inclined, as on FTC-07 and mfcad 10156) give no height and are reported as
  `deferred:inclined plane:*`, reason "a plane inclined N° to the axis (a draft face) has no
  principal station" (`Deferred` gains an optional `reason`).

- With stated locations (`Input.specified`, e.g. a file's own PMI in add mode), the plan treats
  them as joining their stations: a generated plane interval between two stations a stated chain
  joins is conveyed by it, and a stated chain the origin does not reach gets one generated
  connection: to the chain's common reference station when every stated location in it measures
  from one, else to its station nearest the origin. CTC-01's x chain from plane 24 gets one
  location from plane 4 (to 24, 800), not three.

- Planned hole depths are stated from the surface the hole opens on (Draftwright's settled
  rules): `bore.depth` includes every recess outside the bore and the mouth chamfer or
  countersink outside those; a counterbore or outer step counts the steps and spotface outside
  it; far steps count from the far surface. On a square surface a depth is the exact span to its
  floor, published to 0.01 mm. The spindle's bore reads 10 (was 9.2), CTC-05's 254 bore 101.6
  (was 92.08), CTC-04's counterbored 12 mm bores 40 (was 20), and the floors these depths
  measure need no separate location.

#### Changed

- The dimensioning plan never anchors a location to the bounding box (`envelope:*`, a support
  with no faces). Where a bound has no principal plane, locations and the overall extent measure
  from the curved end face(s) touching it, at the tangent station (`Input.ends`, supports
  `end:<faces>:axis:<k>:<min|max>`, `plane: false`): CTC-02's holes at 375, 185 and 230 and its
  overall 680 from the rounded end at x = -340. Only a side with no face on its bound is conveyed
  as having no physical support. A zero-length location is conveyed (`zero length`), never
  dropped silently.
- A face that face accounting calls `Supporting` (a boss's free-end cap no record claims) gets
  no step-level shoulder location; the boss's deferral reports it (threaded_connector_109's cap
  215). Other boss-family planes, including caps a step level claims, keep their interim
  locations. The group comes from the published recognition, a second recognition run inside
  `Input::from_recognition` (about a third of its instructions on cgb202).

#### Tests

- Table-driven unit tests pin every refusal of the section values, cylindrical end surfaces and
  section-recess records.
- `tests/fixtures/corpus.json` is a plain manifest (path and sha256).
- The OpenCascade comparisons are gone: the oracle ledger, `occt_body_measurements`, the face
  area, moment, integral, classification, probe, drawing, face-source, GVP and XCAF PMI
  captures and ledgers, the clipped-cell, envelope, patch-coverage, validity, tilted-probe,
  mass-fixture and built-fixture inventory comparisons, and the capture, evidence and live-OCCT
  tools. Their self-contained checks stay
  (placement invariance, ray parity, exact curves, analytic and independently integrated
  values, haecceity's own PMI read-back). NIST's published expected rows stay.

### 0.7.0-rc.2 (2026-11-29)

#### Fixed

- A far step's planned depth (`far_steps.<i>.depth` in dimensioning) starts where the axis meets
  its tilted far entry plane, as a near step's does (#284), not at the trimmed wall's far reach:
  CTC-02's 115 mm far steps read 19.91329, not 21.92. Recognition records are unchanged.

#### Changed

- The dimensioning plan locates the recognised step levels on every frame axis itself, as
  shoulders on their own axis, so callers no longer add them (Specify did, from 0.5.5). A
  hole's near or far step floor gets no shoulder: the step's depth already measures it. On
  CTC-02 that leaves out eight locations Specify's version gave, each repeating a step depth
  (e.g. 134→132, the 120 mm counterbore's 8 mm). Levels on faces the height ladder leaves to the pocket, boss and turned
  families are located too: an interim location until the planner dimensions those families
  after 0.7.0. Recognition records and snapshots are unchanged.

### 0.7.0-rc.1 (2026-11-28)

#### Breaking (Rust API)

- `Correspondence` gains the `verdict` and `alternatives` fields and is now `#[non_exhaustive]`,
  so later fields will not break code that reads it. Code that built a `Correspondence` literal
  must now get one from `correspond`.
- `correspond` and `correspond_with` return `Result<_, CorrespondError>` instead of
  `Result<_, String>`: `UnreadableVersion { which, found, readable }` or `Malformed { which,
  reason }` (both `#[non_exhaustive]`, with `Display` giving the old text, and
  `std::error::Error`). `READABLE_VERSIONS` is now `&[&str]`, not `[&str; 1]`. The JSON-lines
  service reports an unreadable version as the new code `unreadable_version` (a malformed
  document stays `bad_document`). Python still raises `ValueError` with the same text.
- `Fingerprints` has a new `producer` field, `Thresholds` a new `cross_family_overlap` and
  `Correspondence` a new `edges`.
- Public structs and enums in quiddity and haecceity are now `#[non_exhaustive]`, so later fields
  and variants will not be breaking (clippy's `exhaustive_structs` and `exhaustive_enums` guard this
  in CI). Code that built these structs with a literal must use the constructors (below) or
  `Default` plus field assignment, and a `match` on their enums needs a `_` arm. New `Default`:
  `GeometryItem`, `Compartment`, `ToleranceCell`, `Callout`, `AttributeSet`, `hlr::Unresolved`. New
  `new`: the haecceity PMI model structs with required fields (`Length`, `Angle`, `Value`,
  `Geometry`, `DerivedGeometry`, `Placement`, `DatumReference`, `Dimension`, `Iso286Class`,
  `FundamentalDeviation`, `GeometricTolerance`, `Zone`, `ProjectedZone`, `UnitBasis`, `UnitArea`,
  `ToleranceRelation`, `Standard`, `Thread`, `Knurl`, `Hole`, `RoundHole`, `Material`, `Density`,
  `Note`, `SurfaceTexture`, `SurfaceTextureParameter`, `GeneralProperty`), `brep::{Edge, Loop, Face,
  Solid}`, `geom::Frame` (`const`), `hlr::Projected`, `pmi::CalloutTarget`,
  `presentation::notes::Row`, `removal::Rewrite`, `json::Anchors`, `json::Error`,
  `pmi_json::{Document, DocumentPart}` and `dimensioning::{Datum, Required, Size, Support}` and
  `json::presentation_layout::View`. Kept exhaustive, each with a stated reason: the Part 21 grammar
  types (`RawEntity`, `RawEntityPart`, `Attribute`), `geom::Bounds`, `volume::{Prism, PrismEdge}`,
  `framed_records::Rigid`, `pmi::standards::Iso2768`, the unit struct `presentation::text::Font`,
  and the plain id and value newtypes (`Count`, `Ratio`, `Direction`, the ids).
- `part_input` and `published_records` are no longer public (no caller outside quiddity used
  them). `cli` and `serve` stay public for the binary and the Python wheel but are hidden from
  the documentation: they are not a library API, and `quiddity serve`'s JSON lines are the
  stable interface.

#### Breaking (Python)

- Every function returns Python objects, not JSON text: `recognise`, `recognise_with_evidence`,
  `evidence`, `anchor`, `anchors`, `fingerprints`, `correspond`, `parts`, `solid_inertia`,
  `step_entities` and `capabilities` give a dict (a list for `anchors` and `step_entities`; `None`
  for a missing solid in `solid_inertia`). Drop the `json.loads` around them. `parts` and
  `capabilities` no longer end in a newline, as there is no text. `correspond` also takes the
  dict a call returned for a revision, beside STEP and JSON text.
- `correspond(old_step, new_step)` is `correspond(old, new)`: the parameters take fingerprints
  as well as STEP.
- Every refusal raises `QuiddityError` (except `quiddity.pmi`, which raises `PmiError`), now a
  `ValueError` subclass (it was a `RuntimeError` for caught panics only; the other refusals were
  bare `ValueError`s), with a `code` attribute that is one of `quiddity serve`'s error codes
  (`bad_request`, `unreadable`, `broken_step`, `broken_f3d`, `bad_document`, `internal`). `except
  ValueError` keeps working; code that caught panics with `except RuntimeError` must catch
  `QuiddityError`. Manifest functions raise it with `bad_request`. Error messages of calls that read
  a STEP file now begin with the path (`<bytes>:` for bytes).

#### Python: one part of an assembly, in the caller's frame

- `recognise`, `fingerprints`, `evidence`, `anchor`, `anchors` and `correspond` take an optional
  `part=`, so one part of an assembly is recognised in its own frame and face numbering, as
  Specify reads it with `haecceity::step::read_part`, instead of the whole placed file.
  `correspond` takes `part=` for both revisions, or `old_part=` and `new_part=`. A part is its
  index in `parts()` as an integer or `"pN"` (the manifest's product id); a missing part is
  `QuiddityError` `bad_request`, as is a part for a revision that is already fingerprints.
  Without a part nothing changes. See `docs/python.md`.
- An integer is accepted wherever `"pN"` is, and the reverse: `recognise_product` and
  `recognise_products` take `7` for `"p7"`, and `quiddity.pmi`'s `part` takes `"p7"` for `7`.

#### CLI: `--part`

- `quiddity <file> --part N`, `quiddity evidence --part N`, `quiddity fingerprints --part N`
  and `quiddity correspond --part N` (or `--old-part N --new-part M`) work on one distinct part
  as `quiddity parts` lists it, read as Specify reads it. `N` is `7` or `p7`. `--part` with a
  JSON revision, or with `--old-part` or `--new-part`, is a usage error. `quiddity recognise
  --parts` takes `7` for `p7` and `quiddity pmi read --part` takes `p7` for `7`.
- The stderr of `quiddity evidence` and `quiddity fingerprints` for an unreadable or broken
  STEP file now begins with the path: `quiddity: <path>: <reason>` (it was `quiddity: <reason>`).

#### Serve: `part`

- `recognise` takes an optional `part` and `correspond` takes `part` (both revisions), or
  `old_part` and `new_part`: an integer or `"pN"`. A missing part, a malformed one, both forms
  together, or a part for a revision given as fingerprints is `bad_request`.

#### Rust API

- Added `serve::{recognise_file_part, recognise_bytes_part, fingerprints_file_part,
  read_selected_part, load_part_file, load_part_bytes, parse_part}` and
  `file_api::{evidence_file_part, fingerprints_file_part}`.

#### Added

- Holes gain an optional `far_steps` list (`{diameter, depth, faces}`, widest first): the
  counterbore- and spotface-class enlargements at the far end of a through hole, opposite the
  drilled end. They were previously read from neither end, so their faces stayed unexplained.
  The faces are now defining faces of the hole. The field is omitted when empty, is carried by
  framed records, hole-pattern grouping, dimensioning and the fingerprint (`far_steps.count`,
  `far_steps.<i>.diameter|depth`), and is not set for blind holes or interchangeable-mouth
  holes. Draftwright and Specify will see a new optional `far_steps` on hole records. In the
  corpus only `nist/nist_ctc_02_asme1_rc.stp` changes (unexplained faces 113 to 101); the
  fixtures `radial_fin_housing.step.gz` and `ties/asymmetric_double_mouth.step` change too.
- `features::levels::face_levels_with_faces` and `recognise_risers`, and
  `features::wire_seed::inner_wires`, are public; each reads the part as given, in the caller's
  frame. The level end-margin rule is public as `levels::step_level_end_margin(span)` with
  `STEP_LADDER_BOUNDARY_MARGIN` and `END_MARGIN_MAX_FRAC`. `FaceLevelOptions` and `RiserOptions`
  are built with `Default` and field assignment.
- `presentation::tolerance::iso286_class(code)` reads any ISO 286 class (every letter set,
  either case, grades 01 and 0 to 18) without the deviation table; `fit` still checks the table.
- haecceity `hlr::Exact` and `hlr::Class` derive `Serialize` (feature `json`) and `Deserialize`
  (`json-import`) in serde's default form, so saved projections need no mirror types.

#### Documentation

- The README no longer claims the same results on Windows: Windows wheels are built and the
  Python tests run there, but recognition results are checked only on Linux and macOS (#345).

#### Correspondence

- `correspond` gives a `verdict`: `unchanged`, `symmetric` or `changed`. For a symmetric part
  (another alignment fits as well) `alternatives` lists the old to new face map under each other
  equally good alignment, for example the end-for-end flip of a shaft; `Correspondence::face_map()`
  gives the chosen map. `unchanged` includes a part only moved rigidly. See
  `docs/correspondence.md`.
- `correspond` reads fingerprints of `quiddity-rust/fingerprint/4` as well as `/5`
  (Specify #271: fingerprints stored by 0.5.5 were refused although the part was unchanged).
  The fingerprint version now changes only when the format changes. Across versions, measured
  face values (area, centroid, mean normal) compare at the new
  `Thresholds::cross_version_rel` (0.03), and so does a freeform surface feature's position,
  which is its face's centroid. Every other feature size, axis and position stays strict. `/3`
  and unknown versions are still refused. Fillet chains and groups, which `/4` fingerprints
  lack, are not counted as new features across versions.
- Fingerprints record the quiddity that made them (`producer`, `quiddity 0.7.0`). Two sets whose
  versions or producers differ get the cross-version tolerance (a missing producer differs from
  a present one), so a later accuracy fix that keeps the format does not read every stored part
  as changed. Equal producers compare strictly as before. Recognition output and fingerprint files gain the field.
- `FeatureFingerprint::face_key()` gives a feature's persisted `family:i.j.k` form (Specify's
  ids), so the rule lives in quiddity.
- When the revisions' versions or producers differ, `correspond` pairs an orphaned old feature
  with a new unmatched feature of another family when
  their faces overlap under the face map (Jaccard at least 0.5, best for both): the feature is
  `adapted` with a `family` change and no longer new. `Correspondence::feature_map()` gives the
  old to new feature ids, cross-family pairs included, and `Correspondence::edges` lists the old edges (pairs
  of adjacent faces) with no counterpart, with the reason; `Correspondence::edge_map(&old)` gives
  every edge's map. 0.5.4's blends now map to the fillets of 0.5.5 and later.
- A symmetric part that was not turned (unmoved, or only translated; on a turned part, any turn
  about its axis) and keeps its face numbers is `unchanged`. `symmetric` is for a symmetric part
  that turned, or whose faces were renumbered in the same space (a part alike end for end,
  saved flipped), where which copy is which is a choice.
- A variant record's `shape` trait sorts its field names, so it no longer depends on map order
  (a consumer built with serde_json's `preserve_order` read stored fingerprints as changed).
- Python `correspond(old, new)` also takes fingerprints JSON (or a recognition result holding
  them) for either revision.

## 0.6.0 (2026-11-27)

### Breaking (Rust API)

- `haecceity`: Part 21 records are now wrapped in haecceity's own
  `p21::{Attribute, RawEntity, RawEntityPart}` types, so `step-io` types are no longer part of
  haecceity's public API:
  - `p21::Document::graph()` is removed (use `Document::get()`, `Document::ids()`,
    `Document::iter()`, `Document::header()`, and `Document::max_id()`).
  - `express::validate_document()` and `Edition::validate_document()` now take `&p21::Document`
    instead of `&step_io::parser::Graph`; `express::validate()` and `Edition::validate()` now
    take `&p21::RawEntity`.
  - The `span` field and `span()` method are removed from `p21::RawEntity` (use
    `Document::span()`).
  - `From<step_io::AuthorError>` is removed from `brep_write::WriteError`.

### haecceity

- For #367, upgrade `step-io` from `0.3.1` to `0.4.0`. Keep haecceity's
  `express::complex_reference_drops()` workaround (and its `references_any` pre-check on
  `RecordGraph` / `PackedGraph`) as a second line of defence in `refuse_dropped_shapes`, and
  refuse complex `AXIS2_PLACEMENT_3D` / `AXIS1_PLACEMENT` instances with `StepError::Incomplete`
  rather than returning `None`, because `step-io` `0.4.0` misses inherited complex type
  restrictions when a parent part is omitted, accepts AP242 edition 4 narrowed-select
  violations allowed by earlier editions, and admits complex placement references that
  previously caused a drop. B-rep STEP output from `brep_write` is now AP242 edition 4
  (`{ 1 0 10303 442 7 1 4 }`, application protocol year 2025). Enable
  `serde_json/float_roundtrip` in `haecceity` so `Manifest` JSON round-trips bit-identically
  with `step-io` 0.4's updated `AXIS2_PLACEMENT_3D` frame calculation.

### Meshing on the STEP-selected boundary: #349, #364 and #365, from @xu9299

Fixed:

- Keep interior samples on an affine STEP trim whose evaluated endpoints differ
  from the shared vertices, preserving the area of thin planar faces.
- Resolve selected mesh boundaries in the file frame for placed parts. Respect
  spline knot spans and fine mesh requests when sampling selected edges, and
  propagate spatial-edge fallback to newly refused neighbours in whole-part meshes.

- Mesh edges incident only to freeform faces, and mixed edges with an analytic
  trim carrier, start from 256 uniform parameter segments before chord refinement.
  The six reported narrow faces of `threaded_connector_109` mesh with zero
  folded triangle drops. The adjacent analytic controls on cgb243 retain
  outward winding.

- Face triangulation follows geometrically qualified STEP-selected parametric
  edge curves, with one spatial sampling plan shared by incident faces.
  Compatible spherical caps use a central projection to preserve triangle
  orientation along narrow selected trims. Ordinary boundary selection does not
  require area or flux integration; the spherical-cap compatibility check still
  consults that face's area. Unusable selections or selected loops that still
  refuse triangulation use shared spatial edges instead. Preparing selected
  boundaries can increase both first and repeated mesh-call times.

Changed:

- Meshing reuses freeform surface operands, bounded projection witnesses and
  ordered shared-edge samples. Unresolved bounds keep the original checks;
  geometry tolerances and constraint-crossing rejection are unchanged.

- Selected-boundary preparation reuses immutable curve operands, bounded curve
  checks, inverse seeds and receiving-surface evaluations within one part.
  Mesh parameter loops have a separate cache from integration decisions;
  finite-domain, endpoint and nonfinite fallbacks remain in place.

## 0.5.6 (2026-11-26)

- For #359, expose signed solid inertia tensors in haecceity and Python, with a
  parallel-axis shift and optional centroidal tensors and their reference volumes
  in the `quiddity brep` JSON report. Use the local chart for shallow spherical
  patches when it accepts them. When the radius exceeds 1,024 equal-area disk
  diameters or the chart's projection or integration checks fail, inertia is
  unavailable and `volume_centroid` keeps the legacy, less accurate result.
  Rebase remote single-solid boundaries and scale large parallel-axis shifts
  before squaring.
- For #357, extend the checked along-v trial to spline faces with rational u, single-span
  affine v only, including extruded G2 fillets. Other projected spline primitives can still
  under-resolve their densities.
- For #358, accept a caller-set sheet-metal K-factor in the CLI, serve, Rust and Python.
  The default is 0.5 and each flat pattern reports the value used.
- For #355, use the lifted midpoint's foot on the full spatial curve to detect a complementary
  arc, including for nearly closed edges and offset pcurves. Opposing endpoint tangents also reject
  reversed intervals on nonperiodic spatial splines. Two MFInstSeg face areas still differ
  from 0.5.5 under their files' declared uncertainties. Part `20221123_142528_10473` face 16
  measures 27.436912 mm² (previously 27.368139 mm²) with 1.0 mm uncertainty. Part
  `20221121_154648_8444` face 6 measures 14.994365 mm² (previously 14.959205 mm²) with 0.2 mm
  uncertainty.
- For #353, keep bent sheet-metal bodies with overlapping developments, report bend-relief
  notches, and suppress duplicate prismatic claims on developed skins and reliefs while
  retaining cut-edge positions. Publish measured flange bounds and use them in
  place of pad records that describe exactly one developed flange.
- Run fast and touched Rust tests on Linux for ready PRs, with full Linux and macOS CI on main and for `full-ci` PRs.
- For #341, add defining faces and chain references to fillets. Publish tangent fillet chains
  through spherical and toroidal corners, with their spring edges and groups by radius
  and side that count blend faces and legacy fillet records.
- README: state the cross-platform guarantee precisely. The same features, faces and structure
  on Windows, macOS and Linux, with numbers that agree to 1e-6 (relative above magnitude 1)
  rather than to the last bit; CI checks Linux x86_64 and macOS arm64 against one corpus
  snapshot at that tolerance.

- Public face and solid mass queries integrate STEP's declared master boundary on
  demand, with projected 3D edges as the fallback for unusable trims (#317).
  Recognition, evidence and fingerprints use separate caches and integrate the
  master only on faces with a measured master edge beyond STEP's length uncertainty.
  Recognition charges the deviation samples to the face's integration budget.
  The OpenCascade area and moment inventories record these faces as "boundary source
  differs"; those without an independent check of the master value stay undetermined.
  The oracle ledger's agreed floors fall accordingly, approved by Paul on 2026-11-23:
  face areas 8,822 to 8,711, face moments 6,114 to 5,969, recovery lengths 10,448 to 10,373.

- Fingerprints use `quiddity-rust/fingerprint/5` because the STEP-selected boundary (#317)
  changes face and solid measurements. Regenerate earlier fingerprints from STEP before matching.

### haecceity

- For #351, measure whole and trimmed spherical faces, closed spline faces, and spindle torus
  faces that end at a pole, including their contributions to solid volume and centroid.
  Preserve centroid precision on thin caps and lenses with slightly offset rims, and honour
  declared full-latitude trims on spindle tori.
- For #348, add `hlr::project_with_origin()` and `hlr::project_section_with_origin()` to return
  each projected stretch with its Part-local edge or face origin.
- For #341, add `Part::file_angle_uncertainty()` to read the smallest declared STEP plane
  angle uncertainty in radians, when present.

## 0.5.5 (2026-11-21)

### #307, reported by @earthtojake (text-to-cad)

**Added**

- A caller-set per-face integration budget: `RecognitionOptions { integration_budget }` with
  `recognise_with`, `fingerprints_with` and `evidence_with` (Rust), `--integration-budget N` on
  `quiddity <file>`, `quiddity evidence`, `quiddity fingerprints` and the manifest
  `quiddity recognise`, an optional `integration_budget` in `serve`'s recognise request, and
  `integration_budget=None` on Python `recognise`, `evidence` and `fingerprints`. A work unit is
  one integrand evaluation in a face's area and moment integration (deterministic: independent
  of clock, threads and face order). A face whose integration would pass the budget is abandoned
  at that point (the integrators return, nothing unwinds) and refused alone, as an
  unmeasured face is: an `integration_budget_refusals`
  record (`IntegrationBudgetRefusal`, reason `integration_budget`), `refused` in
  `face_accounting`, records defining it dropped, and the part frame refused
  (`integration-budget`) when it needs the face. The document gains an optional
  `budget: {limit, refused_faces, count, frame_refused}` (also on evidence) only when a
  budget is set; any refused face refuses the frame, since its origin needs every face's
  volume. Without
  a budget the output is byte-identical. Haecceity adds `Part::with_integration_budget`,
  `Part::integration_budget`, `Part::integration_refused` and `mass::IntegrationBudget`.
  Additive in `recognition/6`. Cancellation is not included. For #307 (item 1).

- `step_levels` and `risers` are read along every axis of the recognition frame, not only its z:
  each plane square to the frame's x or y that passes the same area (in that axis's own
  cross-section) and end-margin rules is a level along that axis, published after the z records
  with its `height_axis`, `x_axis` and `y_axis` (risers with `height_axis`); its `z` and spans are
  measured along those axes. A face is in at most one level (a plane has one normal). On every
  axis, z included, a level's face must be flat along the axis (extent at most the 0.5 level
  band): a drafted or sloping face is no level, so 22 corpus z levels that held one are gone or
  lose that face. The new x and y records are not published on any face another family claims,
  a refusal names or body evidence explains, nor on a z level's or z riser's face, nor where a
  level face is one wall of a slot or pocket (an anti-parallel flat face across empty space,
  overlapping it by half, nearer than the pair is long); risers along x or y need a level on that
  axis and are not read from a face that would rise along both. No level on any axis is read
  from a fin or rib face of a `repeating_radial_profiles` record. On the finned housing the rear
  wall faces, the bore shoulder and the sleeve shoulder (left unexplained by the bar-end entry
  below) become levels along the barrel's axis, and the fin sides are no longer levels. Corpus:
  step levels 335 → 487, risers 129 → 131, unexplained faces 2178 → 1851, every other family
  unchanged. `quiddity evidence` (framed and in file coordinates) reports the same step
  levels and risers as the recognition of that reading. Readers that assumed one height axis: see
  [recognition 6](docs/recognition-6.md#levels-and-risers-along-every-frame-axis-for-307-item-10).
  For #307 (item 10).

- The end planes of a round bar or tube are `body` (`stock_envelope`) where they were unexplained:
  an external cylinder spanning the part's whole extent along its axis, closed at each end by one
  plane that joins it convexly and spans exactly its transverse extent. On a finned motor housing
  this accounts for the barrel's two rims. Standoff tops, the sleeve's end, the counterbore
  shoulder and the rear recess and wall faces are left unexplained: a boss's cap is deliberately
  not claimed (a chamfer added to a shaft end must keep its boss `carried`), holes claim no
  shoulders, and no family describes the recess. For #307 (item 10).

- Tapers and V-grooves of a turned body are records of their own, `tapers` and `v_grooves`,
  where they were only cone segments in the `turned_bodies` profile (whose profile is unchanged).
  A taper is one whole coaxial cone, external or internal, between two cylinders, a cylinder and a
  plane, or two planes, with its large and small diameters, length, included angle, axis (large
  end to small) and the `turned_bodies` record it belongs to. A V-groove is two whole coaxial
  cones meeting at a sharp bottom circle or a tiny flat or round, between two equal lands, with
  width, depth, included angle, mouth and bottom diameters. A cone that another record defines (an
  edge break, countersink, drill point or thread), any narrow or 45 degree cone, a cone of 90
  degrees or more included, an internal cone at a plane over 30 degrees, a groove flank, a ridge and a cone ending at the axis
  are never published. New optional families; recognition schema `/6` is unchanged. For #307 (item 6).

- `file_api::anchors` and Python `quiddity.anchors(step, faces=None)` answer many face anchors from
  one parse (`anchor` parses the whole file on every call: 54.9 ms median per face on a 379-face
  part, 1.45 s on a 21 MB one). Rows equal the single-call results; a face with no provable point
  has null `point`/`uv` and a `refused` reason instead of failing the call. `anchor` is unchanged. Where a face's centre lies outside it,
  `face_anchor` falls back to `Part::bounds()` per face, so a whole-part batch on curve-heavy parts
  still does O(faces) work per face.
  For #307 (item 8).

- A convex toroidal edge round that follows a concave cylindrical wall (a slot's or arc wall's
  rounded end, or the top round turning round an inside-corner round): a coaxial internal
  cylinder wall of at most a half turn that meets a plane wall running along its axis, rounded
  into a transverse face, with the torus's major radius the wall's radius plus its minor
  radius, is published as a turned
  `Fillet` of the minor radius, where it was left unexplained beside the straight rounds along
  the slot's sides. A whole bore's mouth ring (still a `blends` record), concave grooves and
  convex ridges inside a bore are not claimed. For #307 (item 7).

- New optional `round_grooves` family: a round-bottomed (toroidal) annular groove, such as an
  O-ring gland or a bearing's ball groove, cut into a bore, onto a shaft or into a planar face,
  with its mouth width, depth, bottom radius and ring diameter. The groove's torus faces are
  its only defining faces; the bore, shaft or planar lands are consulted evidence, so the record
  does not depend on how a bore's holes are split and never claims their faces. These faces
  were unexplained or only in `turned_bodies`. A torus tangent to its neighbours (a fillet) or
  convex (a bead) is not a groove. Schema 6 and every existing record are unchanged. For #307
  (item 5).

- Radial fins that stop short of a barrel's ends (a finned motor housing's 64 fins) are one
  `repeating_radial_profiles` record, as full-length fins already were: the two interior levels
  at which the fins start and end, each with the host circle between the fins, form the profile
  (64 repeats, 256 edges), and the record claims every fin cap, side and tip (320 faces) and
  nothing of the barrel, rear wall, sleeve or standoffs. The four axis-aligned fins are no
  longer reported also as `pads`. Same record shape; a profile of this kind must stand on a
  cylindrical host and be one straight extrusion between its two levels (docs/recognition-6.md).
  For #307 (item 10).

- Documented face index order as a contract (OpenCascade `TopExp::MapShapes` traversal, ascending
  `ADVANCED_FACE` id only when the file lists solids and shell faces in that order) and what
  `face_sources[].instance` means, with `tests/face_index_order.rs` pinning both.

**Changed**

- Recognition no longer integrates a part twice (once in file coordinates to infer its frame,
  once in that frame): its move into the inferred frame carries each face's moment
  integration, the mass it selected and its along-v trial refusals through the rigid motion
  instead of integrating every face again. Each carried value is an exact function of the old
  integrals and the motion: area kept, first moments turned and shifted, second moments
  R·M·Rᵀ with parallel-axis terms, the centroid group re-referred to the moved box centre.
  Refusals and budget-refused faces are not carried. `Part::transformed` itself still carries
  nothing. Values agree with a fresh integration in the frame to round-off. For #307.

**Changed output: face accounting**

- A new face-accounting group, `supporting`: a face that no record claims but that a round
  boss's evidence consults as its cap reads `{"group": "supporting", "record_ids": ["bosses/3"]}`
  instead of `unexplained`, in the same recognition/6 schema (an additive JSON value). Which
  record claims which face does not change, and feature, refused and body still outrank it. The
  six standoff tops of the finned motor housing now read `supporting`, each with its own boss,
  and the counts of `unexplained` faces fall by the faces that move. Rust callers' wildcard arm
  receives `FaceAccounting::Supporting { record_ids }`: the enum is `#[non_exhaustive]`, so
  nothing stops compiling. For #307 (item 10).

**Fixed**

- haecceity: a face on a closed B-spline surface (one the reader does not mark periodic) whose
  edge lies on the surface's seam no longer reads `uv_bounds` across the whole closed span when
  round-off resolves that edge to the far end of the domain. The edge is placed on the side its
  loop occupies, moved by whole spans only and only while it stays inside the domain. The
  truck shaft's revolved cap quarters read u in [0, 1] each, so their interior probes land on
  the face and the boss's free-end cap (and its `supporting` faces) no longer changes with a
  rigid move or a write/read round trip. For #307 (item 10).

- The inner wall of a spoked rim is no longer published as a counterbore of the hub bore. A wider coaxial cylinder whose span overlaps a narrower hole segment's (more than the stack gap) is left out of the hole stack unless a closed annular floor leads inwards from one of its ends: a whole coaxial circle (one edge, or coplanar arcs making a full turn) on a transverse plane at the wall's end, or reached across a torus or cone blend. A collared recess with a wall-to-floor fillet or chamfer, or with faces written in halves, keeps its counterbore; a floor broken by a slot or ribs is not a step in that overlapping case. `curved_wall_corner` no longer claims a round whose curved supports are all at least 4 times tighter than it: cgb242's faces 173 and 185 (pocket end walls drawn round a hub, between R3 corner rounds), its long walls 103 (R51) and 203 (R62), and nine R76/R85 slot-wall patches in cgb202 are no longer published as inside rounds (they are reported as residual cylindrical profiles). cgb242's false d110 counterbore on its d22 hole is gone: the floor test accepts only a transverse plane facing into the wall's span, so a top face reached across an edge round no longer counts. For #307 (item 4).

- A spoked flexure disc or wheel (hub, rim and spokes with open windows) is not a `turned_bodies` record: that family needs the whole boundary to be surfaces of revolution about one axis, with only proved stock flats as the exception, and the spoke walls are not stock flats (they truncate no stock; `flats` no longer publishes them). A regression test pins it on the item 4 spoked-rim fixture, where only the plain stepped disc is a turned body. No output change beyond the flats fix. For #307 (item 4).

- `flats` records are no longer published on the sides of ribs, fins and tabs standing on a
  cylinder. A flat now has to truncate the stock: the chord must straddle the point of the
  plane nearest the axis (a chord wholly to one side meets the cylinder at a concave edge), and
  no vertex of the face inside the cylinder's own axial span may lie beyond its outside
  diameter (before, only "not inside it" was checked, so a fin side running out beyond the
  stock passed). A tab standing a hair beyond the radius is therefore not a flat either. A flat
  that runs on past the cylinder into a chamfer, taper, land or hex collar is still a flat,
  with the same `across`. A block side that a small boss pokes through is not a flat either (the
  boss's cylinder exists beyond the plane; on a real flat it is cut away). Corpus: 12 flats records on rib or lug sides are removed. For #307.

- Planar faces that bound the part's stock are `body` with the new reason `stock_envelope`
  when rounded outlines and edge rounds leave no box corner (a perforated plate's top,
  bottom and outer sides, a flange's sides), instead of `unexplained`. For #307; fin sides
  and tips are not covered. Additive: the schema stays `quiddity-rust/recognition/6`.

- A bore that runs out into a curved wall (the tunnel in a crank block) is no longer published
  as `flat`-bottomed when its end disc leaves only thin crescents of plane at the rim: where
  a curved wall also borders the end, planar supports count as a floor unless no plane face lies
  under the bore axis and they cover under half the bore's section, in which case the bore is `through` and no floor face is claimed. For #307 (item 2).

- A bore with an internal groove (a bearing race's ball groove, a V groove in a ring bore)
  is one hole, not two lands each ending on the groove. Two coaxial equal-diameter internal
  lands are one bore when only faces lying wholly outside the bore diameter separate them
  (no material narrows the bore between them) and the groove is an internal one (a small
  closed set of faces bounded by the lands, not a slot open to the outside) at most a quarter of
  the bore diameter wide and deep; a toroidal groove between two cylinders with a major radius
  under the bore radius no longer reads as a round at the bore's end, so it is not a `flat`
  floor. Lands separated by a web or a
  different diameter stay separate holes, and an end that borders only such a groove is
  `unknown`. The groove itself is a `round_grooves` or `v_grooves` record where it qualifies
  (items 5 and 6). For #307 (item 3).

### #290, #302 and #312, from @xu9299

**Added**

- Owned-snapshot STEP geometry entry points release parsed input bytes before B-rep
  construction; file and recognition snapshot readers preserve the original source digest.

**Changed**

- Stop B-spline boundary cut bisection when the floating-point bracket stops changing,
  and reuse identical cut searches across the integration passes of an open spline face.
  From #312 (@xu9299).

- Geometry provenance and declared-unit metadata use lossless packed STEP records,
  decoding selected attributes or the current record without retaining a second
  owned graph. Face and edge identity, reference validation, refusals and assemblies
  are unchanged.

- Complex-instance reference checking at STEP import scans packed records for references
  to complex instances and decodes only the records that have one, instead of decoding every
  record whenever a file has a complex instance. Output is unchanged. Follow-up to #290,
  at the maintainer's suggestion. `UnitReader::get` and `real_text` now assert in debug
  builds that they are not used on a packed graph, where they would return `None`.

**Fixed**

- Faces with a very large B-spline net or a long helical edge (threaded fasteners and sweeps
  along a spline as some writers emit them) took minutes in face integration: the inner
  integral crossed every knot span (or radian) at every boundary node. A B-spline face with
  many u spans and few v spans, and a cylinder or cone whose loops run through many radians,
  now integrate along v, checked against their own half-panels and falling back to the stock
  form where the check fails; a node moving along a parameter line of a very large net is not
  evaluated, and a node's knot piece is found by search. Over the 43 springrep files that
  exceeded 30 s, instructions retired fall 6 to 100 times (49 times in total); recognised
  values agree to round-off (at most 1e-9). xu9299 independently found the same approach
  (the other Green's-theorem form) and the narrow-dip counterexample in #302, and found that
  the stationary-node test scaled motions by the whole knot vector rather than the active
  domain, which skipped a real edge's nodes when a writer padded the end knots. For #302.

### #293, reported by @vahid8

**Fixed**

- Reading a STEP file no longer sizes per-solid work by every face in the file: the import's
  outward-shell proof and the ray casters keep their face boxes and membership for the
  solid's own faces, the unresolved-face and unresolved-edge lookups search a sorted list, and
  the part list built from a file's instances, faces and assemblies is looked up once for the
  file, not searched per part (it grew faster than the number of parts). Output is unchanged.
  For #293.

- `StepFile::part(index)` no longer rebuilds against the whole file for every part. It reads the
  part from a document of that part's own entities (its product chain, shape representations
  and what they reach, with the file's unit context), so reading every part costs in proportion
  to the parts, not parts times file size; a part that document cannot reproduce exactly is
  read from the whole file as before. Output is unchanged. For #293.

- The manifest's `common` no longer grows with the number of products. A shape representation's
  context and units, and a product's own product and definition contexts, that only one product
  reaches now travel in that product's ranges, as geometry-only contexts already did. The
  contexts of assembly products (the writer gives each its own) are read only for the placement
  document and stay unowned, like the assembly entities that reference them. `common` keeps what
  several products share. Each `read_product` therefore parses the product and the truly shared
  records, not every product's and sub-assembly's contexts (reading every product grew about 3.5
  times per doubling of the products). Reads are unchanged, and the format stays
  `quiddity-manifest/2`: the reader version check already refuses a manifest from another
  haecceity version, and a product read joins `common` and the product's ranges whatever they
  hold. Code that reads `Manifest::common` directly, as `examples/support/assembly_layout.rs`
  did, must look in the product ranges for a product's contexts. For #293.

- `Manifest::read_product` reads its ranges by position on Unix and Windows (`read_at`,
  `seek_read`), so one `&File` can be shared by threads reading different products. On Unix the
  `File`'s cursor is neither used nor moved; on Windows `seek_read` moves it, which does no
  harm because every read is positional. The signature is unchanged. For #293.

### Other

**Added**

- An edge break on the rim of a conical body (the base of a cone, either end of a frustum) is
  published as a turned `Chamfer`, where it was absorbed as an unexplained cone in the
  `TurnedBody` profile. A narrow coaxial cone between an end plane and the body's cone, joined
  convexly and shorter than that cone, with equal legs (a C x 45 degree break; other angles and
  two-distance cones are left alone), is read like the existing chamfer of a cylindrical body,
  with the legs taken along the end plane and along the body's cone from the virtual sharp rim.
  The profile is unchanged and both records list the cone face. Hole mouth cones stay nested in
  `HoleRecord.mouth_chamfers` (#244). The recognition schema stays at 6. For #298.

- The recognition document states a part's several solids and its void shells in an additive
  optional `bodies` field (`solids`, `void_shells`, and with several solids each solid's
  `solid_faces`), and the CLI and `serve` warn when a part holds more than one solid. Records
  are still found over the part's faces together, so a caller that needs one body at a time can
  refuse the part or split it by `solid_faces`. Absent for a single one-shell solid; schema 6
  and every record are unchanged. `Recognition` and `RecognitionDocument` (non-exhaustive) gain
  the field, and `recognition::Bodies` is new. For #300.

**Changed**

- Edge fillets are reported at any radius. The absolute 0.6 mm floor is gone: boxes and prisms
  with every edge rounded at about 0.3 to 0.55 mm, which gave no fillet record at all, now
  report all twelve rounds, and small rounds elsewhere (R0.2 to 0.55 on CAD parts, root
  fillets on gears) report as fillets instead of generic blends. The tangent-wall, sweep and
  material proofs are unchanged; only rounds under 0.0005 mm, which would publish as radius
  0, stay unreported. For #297.

**Fixed**

- A planar chamfer is no longer read from the flats of a polygonal section. A bevel between two
  principal-plane walls was published whenever it stood between them, so the flats of a hexagonal
  or irregular polygonal prism whose neighbours happened to lie on principal planes became
  "chamfers" with the flat's bounding-box legs (2.517 / 1.453 at 30 degrees from the middle of a
  hexagon flat, where the file's chamfers are 0.524 / 0.524; about 2.8 / 2.7 for one unequal
  chamfer of 0.823 / 1.601). A bevel whose leg takes a third or more of a wall's width is now kept
  only if that wall's far end meets a perpendicular wall, another bevel or a blend, or the oblique
  plane it runs on into does not close a convex section round to the bevel (a groove, dovetail or
  step is no polygon); a wall that
  runs on into an oblique plane that is no bevel belongs to a polygonal section, and its bevels
  and flats are no longer claimed. A short break beside some other oblique face is still a
  chamfer. The chamfers of 120-degree and other non-perpendicular vertices are still not
  recognised (a miss, no longer a wrong record); a hexagon with two opposite chamfers still
  reads as an octagon with four bevels. Chamfers of rectilinear corners, including large ones and
  an L section's, are unchanged. For #301.

- A face whose area and centroid cannot be computed (a cylinder bounded by one closed circle,
  as some converters write a degenerate face) is left out of recognition and published as an
  `unmeasured_face_refusals` record (`UnmeasuredFaceRefusal`, reason `unmeasured_face`; its
  face is `refused` in `face_accounting`). Before, a hole could be recognised on it with
  invented values (depth 0, `flat`). Records that define the face are dropped (and, in `blends` and `helical_springs`, those that consult it);
  the rest of the part is recognised. Additive in `recognition/6`. The part frame is still
  refused (`unmeasured-face`) because the volume needs every face, so such a part is
  recognised in file coordinates. specify-core must stop refusing the whole part on this
  face (`describe_faces`). For #303.

## 0.5.4 (2026-11-16)

A patch release for Specify and draftwright 0.6.0-alpha.4: a hole's counterbore, spotface,
outer-step and countersink sub-records list their own faces (specify-core#180), and
volume-fraction checks look for an early rejection in the widest slab first (#291). The
change is additive; recognition output is unchanged.

### Added

- A hole's nested `cbore`, `spotface`, `outer_steps` items and `csink` publish an optional,
  sorted `faces` listing the faces the recogniser located for that sub-record, omitted
  when unknown. The parent hole's `faces` is unchanged. Additive within recognition/6;
  fingerprints are unchanged. For specify-core #180.

### Changed

- Volume-fraction checks try the widest original height slab first when looking for a
  sufficient rejection witness. Complete sums retain their original order, integration
  rules and refusal checks; partial values cannot establish acceptance.

## 0.5.3 (2026-11-15)

A patch release for draftwright, Specify and build123d-mcp: each part's declared length unit
(for drawing inch designs in inches), boss heights with short filleted tops (specify-core#181),
hole depths from sloping entry faces, recovered spline face integrals, and faster wire-seeded
recess discovery. The public API gains two additive items; existing output is unchanged except
where the fixes below say.

### Added

- `Part::declared_length_unit() -> Option<pmi::LengthUnit>` and
  `step::PartDefinition::declared_length_unit` expose the length unit declared by each
  part's own shape-representation contexts, using the semantic PMI reader's exact unit
  resolver. Missing, invalid or conflicting declarations return `None`; unrelated file
  contexts do not choose a unit. Plain shape-equivalence links are followed conservatively
  in both directions. Metadata is read best-effort from the importer's existing graph;
  metadata errors discard the declarations without changing geometry import or its errors.
  Semantic PMI retains its lenient first-resolvable-unit policy. Geometry remains in
  millimetres and output is unchanged.

### Fixed

- Boss heights include convex tangent top rounds even when shortening leaves less than
  twice the fillet radius in straight shaft. Torus legs are bounded by their own radius
  and the boss radius; non-tangent junctions are excluded and the long-cone guard remains
  in place (specify-core#181).
- Dimensioning measures straight hole depths from the axis intersection with a sloping
  planar entry face, including counterbores, spotfaces and outer steps. Perpendicular
  and nonplanar entries, recognition measurements and through traversal lengths are unchanged.
- Recover refused trimmed spline face integrals using the file's explicit master trim curves,
  with sampled 2D/3D agreement checks against both face diagonal and area/perimeter scales,
  and bounded inner and outer quadrature errors (#245). STEP export now preserves source
  `PCURVE_S1`/`PCURVE_S2` flags on raw B-spline/Bézier master slots even without recovery or a
  mass query, while retaining source `CURVE_3D` flags. This changes 1,126 faces across the 11
  flagged corpus files versus the previous writer on main.

### Changed

- Wire-seeded recess discovery follows the queried edges' face ownership instead of
  repeatedly comparing every neighbour of a many-loop opening. Unique opposite-use
  pairing and the resulting seed face sets are unchanged. From #282 (@xu9299).
- Section passage mouths use the same query instead of a private copy of the old scan
  (#283).

## 0.5.2 (2026-11-13)

A patch release: faster recognition with byte-identical output, contributed by xu9299. No API
change. Measured against 0.5.1: about 18% less CPU on per-product assemblies, about 48%
less memory when writing evidence, about 8% less CPU on large freeform parts.

### Changed

- Serialize physical evidence records once per document; existing output and refusal contracts are retained.
- Reuse native recess discovery within one context and ownership mode; existing output and refusal contracts are retained.
- Share immutable ray-query geometry within a part; existing output and refusal contracts are retained.
- Reuse exact NURBS operands within a face integral; existing output and refusal contracts are retained.
- Stop volume queries when their existing answer is already settled; existing output and refusal contracts are retained.

## 0.5.1 (2026-11-13)

A patch release: additive API, no breaking change.

- **GD&T frames match CAD's native TOLERANCE.** New `haecceity::presentation::gdt::cad_control_frame`
  and `cad_datum_frame` lay frames out as CAD does: 2.5 mm text (`gdt::TEXT_HEIGHT`, intended
  pen `gdt::TEXT_PEN` 0.25 mm), a box twice the text height (5 mm, was 6 mm), each cell its ink
  plus the text height. The symbols and text are strokes and arcs from QCAD's public-domain
  `gdt` and `Standard` fonts (credited in `NOTICE`), so `Callout::letters` is empty for frames
  and `strokes`/`arcs` after `frame_strokes` carry all the ink; `runs`, `cells` and `cell_boxes`
  are unchanged in meaning. `gdt::cad_frame_missing` reports characters neither font has.
  `presentation::tolerance` and `presentation::datum` now use them, so written presentations
  change (the committed written fixtures were regenerated).
- `control_frame` and `datum_frame` are unchanged and are superseded by the new functions;
  they will be deprecated in the next minor release.
- The text layer's coverage of the characteristic symbols (the private `glyph`) now draws
  from the `gdt` font instead of the hand-made strokes.

## 0.5.0 (2026-11-12)

Upgrading from 0.4.9:

- **Rust API.** Recognition records, evidence and fingerprint documents, reports,
  refusal/error types and options are `#[non_exhaustive]`: add fallback match arms,
  destructure with `..`, and build values with `Default::default()` or the provided
  constructors ([Rust API evolution](docs/rust-api.md)).
- **Fingerprints are `quiddity-rust/fingerprint/4`.** `correspond` refuses stored `/3`
  fingerprints; re-fingerprint each part from its own geometry with this release.
- **Assembly manifests are `quiddity-manifest/2`,** one instance per assembly occurrence.
  `/1` manifests are refused; rescan the source.
- **Recognition schema stays `quiddity-rust/recognition/6`.** New families and fields are
  additive.
- Thanks to @xu9299 for shared recognition/evidence analysis (#227), recess evidence
  without solid ownership (#234), Windows snapshot provenance paths (#237) and faster
  face integration (#246).

### Breaking (Rust API)

- Recognition records,
  evidence and fingerprint documents, reports, refusal/error types and defaultable
  recognition options are now `#[non_exhaustive]`. Match extensible enums with a
  fallback arm and destructure extensible structs with `..`. Construct options with
  `Default::default()` then assign public fields; use the provided constructors for
  caller-authored values. See [Rust API evolution](docs/rust-api.md) for the full list
  and the closed value types deliberately kept exhaustive.
- Presentation text placements, callout geometry, polyline roles, evidence statuses
  and face-accounting groups are also non-exhaustive; use `TextPlacement::new` or
  `presentation::Callout::default()` for construction and handle unknown variants.
- Breaking public Rust API changes require a minor bump before 1.0. This includes
  field/variant additions on exhaustive types and removing or feature-gating APIs.
  CI checks both published crates against their latest stable crates.io release;
  a non-empty Unreleased Breaking (Rust API) section sanctions a pending minor bump.
- **Breaking (fingerprint format):** fingerprints are `quiddity-rust/fingerprint/4`
  (`FINGERPRINT_VERSION`). Values changed several times within `/3` (#71, #84/#85, #92,
  #100, #118, #134, #189) without a way to tell which vintage a stored fingerprint has, so
  `correspond` now refuses `/3` with an error asking for the part to be re-fingerprinted.
  Consumers that store fingerprints must re-fingerprint each part from its own geometry
  with this quiddity; there is no migration. The `/4` values are this release's values;
  the structure and fields are unchanged. Recognition schema stays `/6`. For #254.

### Changed

- Face integration reuses complete cached moments, skips kink searches that cannot
  affect refinement, and stops once an accepted leaf makes the existing refusal
  inevitable. Integration nodes, error criteria and returned results are unchanged.
  From #246 (@xu9299).
- **Breaking (manifest format):** assembly manifests are `quiddity-manifest/2`, with one
  `instances` entry per assembly occurrence. A product's solids and surface models are all
  placed by that one entry; `/1` listed one entry per body, so a multi-solid part was placed
  over itself several times. `/1` manifests are refused with "rescan the source". From #190.
- Section-recess candidates whose faces have no solid owner (open shells, or faces dropped
  in a degraded run) no longer fail evidence for the whole file. recognition/6 gains a
  `section_recess_source_refusals` family naming those sources; a returned projection error
  now gives a partial result (`complete: false`) instead of an evidence error. Eligibility
  checks the defining and consulted faces, so a candidate consulting a face on another solid
  is refused ([evidence](docs/evidence.md)). `SectionRecessProjection` gains
  `source_refusals` and is `#[non_exhaustive]`. From #234 (@xu9299).

### Documentation

- haecceity states its scope: it reads, queries and writes B-reps and does not model them
  (README "Scope", crate docs and the crates.io description). From #203.

### Fixed

- Refuse incompatible complex targets in schema reference slots throughout shape
  topology and geometry, and loops with neither edges nor a vertex. Empty programmatic faces no longer panic in loop placement.
  Nine regression inputs and 256 time-bounded token mutations exercise this path;
  the mutation harness also rejects caught family panics.
- Python native entry points catch internal Rust panics as `quiddity.QuiddityError`
  (a `RuntimeError`, caught by `except Exception`) with the panic message. Normal
  input errors retain their existing `ValueError` / `PmiError` types.

- PMI edition upgrades report R4 repairs for unset required `label`/`text` attributes,
  writing empty strings without inventing identifiers or other values. Ordinary AP242
  writes preserve those defects; Add refuses source-record repairs with their kinds and ids.
  **Rust API:** `UpgradeRepairKind` gains `R4UnsetRequiredString` and becomes
  `#[non_exhaustive]`; matches need a fallback arm (see Breaking above). **CLI and Python:** a write
  report's `instances.replaced` counts distinct records, so a record with two repairs
  counts once.

- Mass quadrature judges tangent rank independently of the UV parameter scales. The narrow
  spline sheet `captured/.../2fe0e2383b80a0b8` now has its true area (10 mm², was 0.011),
  and the recovery length and tolerances derived from it follow.
- A solid whose face normals are mixed (some inward, some outward) and whose volume is
  negative has its inward faces repaired, but only when every face's material side is
  proved, the wires stay coherent, the mass becomes positive and every repaired face is
  re-proved outward. `input_repairs` reports `solid 0: mixed face senses repaired (N faces)`.
  The check is cheap and looks at the first eight faces, so it is face-order dependent: a
  shell whose first decisive face is outward is not repaired
  ([recognition trust](docs/recognition-trust.md)). In the fixtures, MFCAD++ (test split)
  and MFInstSeg it fires only on `truck_master_shaft_hole`:
  - its volume is now +46140.66 mm³, where it was −47426.50;
  - its Ø30×40 outer cylinder is a `BossRecord` Ø30 h40 instead of a flat-bottomed
    `HoleRecord` 40 deep;
  - its fingerprint normals, convex/concave adjacency and frame refusal
    (`no-analytic-direction`, was `no-material`) follow.
- Two known differences from OCCT are recorded. Both are checked by independent integrals
  that agree with ours, and neither changes a comparison band:
  - `truck_master_shaft_hole` is 1.12e-4 above OCCT, which builds approximate cap pcurves.
    The part's bore intersection curves lie up to 0.12 mm off their surfaces, so its
    volume is only defined to about 2e-4 (the design intent is 46139.11 mm³).
  - `varying_pitch_sweep` differs by 4.2% in volume because OCCT integrates its open pcurve
    wires without closing the gaps. OCCT's own mesh agrees with ours, and `tools/gvp.py`
    counts it as `KNOWN-REFERENCE` while ours stays within the band of that mesh.
- The snapshot tool uses `/` in manifest-relative paths so Windows input digests
  and nested snapshots can be checked against the same provenance manifest. From #237
  (@xu9299).

- Mass integrals wrap closed spline tangents with their points and use consistent
  containment and integration domains for seamless torus bands. This restores the
  missing cylindrical areas in NIST STC-10 and the toroidal area in FTC-11, and
  corrects four adjoining STC-10 faces. Volume centroids and face moments now
  require valid mass integrals instead of accepting rejected face contributions.
  Mass validity shares the moments' quadrature and the existing per-face cache,
  avoiding a separate mass pass on faces first queried for their moments.

- Closed rectangular pockets with analytic floor rounds retain their full depth and
  vertical corner radius (#228), extending the blind-recess floor-claim work (#205,
  #207). Optional `floor_radius` reports a proved uniform floor radius;
  `floor_fillets` attaches each treated face, supporting wall and local radius to
  the pocket, including mixed sharp/rounded floors. Open slots stay slots.
  FTC-08 has the same defect: pockets 8→9, slots 4→3 and fillets 95→91.
  Its surviving slot ranks 1–3 become 0–2; fillet ranks 66–73 become 64–71
  and 76–94 become 72–90. Existing pocket ranks and the other 99 corpus
  parts are unchanged. Face-specific inventory loss entries retain the historical
  slot/fillet baselines and tighten all three FTC-08 pocket floors to nine.
  The six existing section projections remain unchanged; one explicit refusal
  records the newly recognised pocket's unsupported toroidal floor geometry.
  Ball-end corners with equal wall/floor radii use spherical patches; their floor
  faces are owned once by the pocket. Floor-treated pockets supersede duplicate
  prismatic readings, and raw slot fallbacks survive until a pocket is accepted.
  Unsupported nonanalytic revolution floor transitions issue `PocketRefusal`
  rather than a truncated-depth pocket. FTC-08 raw slot candidates return to four;
  its physical slot loss allowance is retired while accepted ranks stay unchanged.
  Across revisions, adding a floor fillet to an existing pocket matches as an
  orphaned feature plus a new feature, as a `None`→`Some` corner radius already does.
  Shared per-solid floor analysis, early mouth checks and reuse of legacy cavity
  completion avoid repeated graph walks on parts without floor-blended pockets.

- Internal bevel leg ties use intrinsic support area; symmetric ties remain unordered in
  fingerprints. Feature-policy angular tolerances retain slightly noisy STEP supports,
  with the slope angle measured on the actual supports rather than an ideal right angle.

### Added

- `assembly_layout` example generates contiguous, interleaved and seeded shuffled
  assemblies, and streams scale fixtures with fresh product ids, grid placements
  and expected-count sidecars. Copied reference closures include AP242 presentation
  dependencies, and synthetic ids stay ordered within copy strides. Fixture/gramil CLI tests compare all three layouts
  with whole-file recognition; a 200 MB acceptance checks memory/limits paths.

- Product recognition over [assembly manifests](docs/assemblies.md): `manifest`
  scans STEP (including gzip); `recognise --manifest --out-dir` reads selected
  product ranges, checks hashes and writes product JSON, transforms and refusals.
  Selected path manifests stream metadata and full assembly instances while retaining
  only requested products; extracted geometry is parsed once.
  Shared geometry has explicit whole-file fallback. Python exposes `manifest`,
  `recognise_product` and a lazy `recognise_products` iterator.

- CAx-IF geometric validation property parsing with dimensional unit conversion and
  product/occurrence associations, plus a local haecceity/GVP/OCCT accuracy tool
  and relative-tolerance CI coverage. See `docs/geometric-validation.md`.

- haecceity’s `step::manifest` scans large STEP assemblies into serde manifests and reads
  individual products through checked byte ranges, with source/product hashes, hierarchy and
  placements, topology IDs, shared-geometry refusals, and an optional mapped index (#190, PR 1).
  The optional structured Part 21 lexer reads bounded chunks across arbitrary boundaries,
  while lossless editing retains its original extent scanner. Manifests store the ordered face
  map; existing product reads supply edge numbering. Context ownership and all post-scan
  placement/hash work use compact indexes and one forward replay, including gzip sources.

- `recognise_with_evidence` shares recognition and evidence analysis, preserving both
  complete outputs and evidence refusal reasons. From #227 (@xu9299). See [shared analysis](docs/shared-analysis.md)
  for the Rust file/bytes APIs, Python binding and type declaration.

- `internal_bevels` recognises bounded concave planar corner treatments with measured
  support legs, angle and run, backed by a complete material-filled wedge proof (#213).
  The optional sibling family preserves existing chamfer ranks and saved Spec references;
  ambiguous ramps, draft, slanted steps and conical countersinks remain excluded.

- `polygonal_oblique_through_steps` recognises slanted through steps with more
  than four principal-wall corners, preserving the full outline, seam run, height,
  slant angle relative to an explicit `through_axis`, and defining walls (#212).
  The principal polygon is published as `floor_outline`. A separate optional family preserves
  legacy oblique-step ranks and saved Spec references. MFInstSeg class 10 maps
  additively to the new family; ambiguous boundaries and blind wedges are refused.

- `local_steps` recognises rectangular step remnants ending inside a solid, with
  explicit run endpoints, height/depth directions and dimensions, and unique
  perpendicular end-face evidence (#211). The separate optional family preserves
  existing `through_steps` ranks and saved draftwright Spec references. MFInstSeg
  class 8 now maps to both families; blind or ambiguous ends remain excluded.

- Optional additive `superseded_by` references on groove-derived holes and bosses,
  and `source` references on section recesses with identical source-family defining
  faces (#204, #206). All records, claims, order and IDs are retained. The MFInstSeg
  scorer honours `superseded_by` while retaining `source`-marked recesses for each
  class's existing mapping; schema 6 and existing consumers remain compatible.

## 0.4.9 (2026-11-07)

Upgrading from 0.4.8: recognition schema `/6`, fingerprints `/3`, `quiddity-rust/evidence/1` (one additive key), the `haecceity.pmi/1` schema and the PMI reader string `/19` are unchanged. **Rust API:** `EvidenceDocument` is not `#[non_exhaustive]` and gains `edge_sources`, so code that builds it with a struct literal must add the field (#202). `quiddity::cli` and the `quiddity` binary now need the default `cli` feature: a build with `default-features = false` (for example, to leave out `presentation`) must add `features = ["cli"]` to keep them, or leave it out to keep clap out (#201). The command line is now parsed by clap (#199); see Changed for the usage cases that now exit differently. Recognition output changes where a circular blind step cut by a second feature is now recognised in place of a `cylindrical_profiles` record (#215).

### Added

- `quiddity completions SHELL` (#199) prints a shell completion script (bash, zsh, fish,
  powershell or elvish) to stdout; the README gives the install one-liners. `quiddity
  --version` prints the version.
- **Evidence (#202):** `quiddity-rust/evidence/1` gains `edge_sources`, parallel to
  `face_sources`: per edge, the STEP `EDGE_CURVE` `{entity, instance}` it was read from, or
  null. The key is additive, so the schema version stays `/1` (as for `failures`); existing
  keys and values are unchanged. **Rust API:** `EvidenceDocument` (not `#[non_exhaustive]`)
  gains `edge_sources`, so struct literals need it; new alias `EvidenceEdgeSource`.
- **Python (#202):** `pmi.read(step, findings=True)` returns `(document, findings)`, keeping the
  reader's findings on the selected part (or no part) from a successful read; without the
  argument the result is the same dict as before. `quiddity.parts(step)` returns exactly
  `quiddity parts`' JSON. `quiddity.step_entities(step)` lists the file's DATA instances in
  file order: `#N`, entity type (each leaf of a complex instance) and referenced instances.
  **Rust API:** new `file_api::parts` and `file_api::step_entities`; `quiddity parts` now goes
  through `file_api::parts`, with unchanged output.
- `correspondence::congruent(a, b)` proves two parts geometrically identical: it returns a
  proper rigid motion taking `a` onto `b` with the face pairs, or `None`. It tries an exact
  B-rep match, the centroid translation, then `align`, and accepts a motion only when every
  face matches and samples of the trimmed faces agree both ways within 1e-5 mm. Names are never
  read, and mirror images do not match. `congruent_with(a, af, b, bf)` takes fingerprints
  already made, for comparing one part against many. It moves draftwright's pack check into
  quiddity for Specify to share (#209, for specify-core#150). haecceity gains `Part::same_brep`,
  the exact B-rep comparison.

### Changed

- Accepted flat-bottomed blind holes and blind pockets now claim a planar floor when
  every boundary edge joins their own deepest walls. Shared floors remain context;
  existing claims and recognition decisions are retained (#205, #207).

- The `quiddity` command line (the binary and the Python console script) is parsed by clap
  instead of by hand. For everything that worked before, commands, flags, defaults, exit
  codes, output and refusals are unchanged, as are the messages for values checked by quiddity
  (`--part`, `--mode`, `--presentation`). Help and usage errors are clap's (`Usage: quiddity
  …`, on stderr with exit 2 as before). Newly refused or changed: `pmi json` usage errors (a
  missing argument or `-o`, an unknown command, an unknown, repeated or valueless option) exit
  2 instead of 1, with clap's message (a bad `--part` value is still refused with exit 1);
  `evidence --framed` with no file exits 2 (was 1, `--framed` read as the file); a trailing
  flag with no value is reported by clap; `-h`/`--help` after a command (`parts`, `evidence`,
  `fingerprints`, `capabilities`, …) shows its help and exits 0 (was an error: 1 where read as
  a file, 2 for `capabilities`); `-V` prints the version (was read as a file, exit 1); a file
  to recognise named `completions` must be given as `./completions`. Newly accepted: a positional after
  the flags (`evidence --framed part.step`, `pmi read --part 1 part.step`), `-- FILE`, and `--option=VALUE`
  (`--output=out.step`). The command line is the root crate's default `cli` feature, so a
  library build can leave clap out (`default-features = false`) (#199, #201).

### Fixed

- Circular blind steps remain recognised when a secondary cut adds a convex planar
  neighbour along an intact cylindrical wall. Geometric corner supports and a complete
  wall boundary proof prevent admitting interrupted walls (#208, #215).

## 0.4.8 (2026-11-06)

Upgrading from 0.4.7: recognition schema `/6`, fingerprints `/3` and the `haecceity.pmi/1` schema are unchanged. The PMI reader string moves from `haecceity-pmi-read/17` to `/19`.

### Added

- `StepFile::placed(&self, keep: &[usize])` reads selected placed body instances in file
  coordinates, keeping their original STEP entity and instance identities for PMI
  attachment (#194, for #111; thanks to @xu9299).
- General notes now have a default AP242 Notes saved view, facing their annotation plane
  and framing the part and notes together upright. Add preserves foreign views/defaults
  and reuses its own Notes view. Edition-1 Add writes skip the optional view; Replace
  upgrades edition 1 to edition 4 only when the view can be written. In assemblies,
  only the first eligible part gets a Notes view. Notes on several planes or with
  several text orientations produce a factual finding instead. `PmiRead.saved_views` lists saved views,
  and replace/remove clean up the writer's Notes view. The CLI reader binding is now
  `haecceity-pmi-read/19`: default views no longer produce a face-less shape-aspect finding,
  and material identifier fallback preserves absence of a separate name.

  Notes view windows lie on the view plane in camera coordinates, with explicit 3D
  placements, and the Notes model lists its planes' callouts directly, matching NIST CTC-02
  and SFA 5.41 (#198).
- **Rust API:** `PmiRead` (not `#[non_exhaustive]`) gains `saved_views: Vec<SavedView>`, so
  struct literals and exhaustive patterns need it. New: `pmi::SavedView`. `WriteReport`
  (non-exhaustive) gains `saved_view_findings`.
- **CLI and Python:** write reports gain `saved_view_findings` as an optional key.

### Changed

- Materials without a separate name repeat their ID as description, avoiding empty
  semantic text while preserving the reader round trip (#198).
- PMI writes give new draughting models unique names to satisfy UR1, including on
  assemblies without notes. Appended models use names such as `PMI callouts (2)` or
  `datum feature symbols (2)`; preserved presentation linking models also use suffixes (#198).
- Contributions are taken under Apache-2.0 with a Developer Certificate of Origin sign-off
  (`git commit -s`) instead of the Contributor License Agreement; `CLA.md` and its workflow are
  removed, and a DCO check runs on pull requests from forks (#192, #197).
- **PMI presentation follows the CAx-IF PMI Recommended Practice 4.1 (#193):** source leaders are
  tessellated within their callouts (no bare polyline curve occurrences); placeholders carry a
  direct axis placement, the standard PMI type names and links to their semantic PMI; curve sets
  use Table 18 names (`note`, `label`, ...). Alignment moves from placeholder names to AP242
  identification metadata, and older files remain readable. PMI writes add the recommended-practice
  reference to FILE_DESCRIPTION, replacing an older PMI reference and keeping everything else.

## 0.4.7 (2026-11-04)

Upgrading from 0.4.6: recognition schema `/6`, fingerprints `/3` and the `haecceity.pmi/1` schema are unchanged. The PMI reader string moves from `haecceity-pmi-read/15` to `/17`.
- **Sealed interior voids are not holes (#189):** a closed internal cavity (a void shell of the solid) is reported only as `interior_voids`, no longer also as `holes` and `hole_patterns`. Every sealed shell, spheres included, now gets an exact `closed_shell` record from its shell volume, so existing void records' volume and sample fields, and their fingerprints, change. Existing `interior_voids` ids keep their order. Holes that open to the outside are unchanged.
- **PMI round trip on the NIST CTC/FTC models (#188):** all ten available CTC/FTC AP242 files round-trip with empty differences, and the NIST strict test runs in CI.
  - Dimensions with no stated value are written through unchanged, with no refusal from `write` or `validate` (Python no longer raises `PmiError` for them), no invented value and no nonconformance finding.
  - A projected zone whose end has no geometry is kept and written; the reader reports it as a `fact` finding (it was `nonconformance`).
  - Anonymous attribute units are matched by content, so PMI carried into a new file (`quiddity brep --pmi`) binds the same unit; that path also writes the standard mass units it needs.
  - Replace keeps datum support shared with PMI it can't read, and rebinds it only to equal replacement datums (`WriteReport.retained_shared`).
  - Upgrade repair R3: when the written PMI needs a newer AP242 edition, INTEGER representation items written as exactly integral REALs are written as INTEGERs, each reported.
- **Rust API:** `FindingKind` gains `Fact` and `UpgradeRepairKind` gains `R3IntegerLiteral`; neither enum is `#[non_exhaustive]`, so exhaustive matches need an arm. `pmi::write::WriteReport` (non-exhaustive) gains `retained_shared: Vec<u64>`. New: `Finding::preserved_fact` and `Part::shell_mass` (signed volume and area of a closed shell).
- **CLI and Python:** write reports gain `retained_shared` as an optional key; PMI JSON findings can now have `kind: "fact"`.

### Details
- Recognize sealed cylindrical voids only as `interior_voids`; exclude their
  cylinders from holes, hole patterns, and hole-derived records while retaining
  complete void face accounting. Exterior-connected holes are unchanged.
  Every sealed shell, including spheres and cavities missed by the air-sampling
  grid, now receives a `closed_shell` record using shared shell evidence and
  boundary-integral volume. Existing sealed void records' volume/sample fields
  and fingerprints change accordingly; sampled record IDs retain their order.

- Finish #142's strict CTC/FTC STEP → PartPmi → JSON → PartPmi → STEP gate;
  run the NIST-only test in Linux CI and retain the opt-in corpus-wide run.
- Preserve dimensions with no stated value without a refusal, invented measure
  or nonconformance, including their principles and qualifiers. Preserve projected
  zones whose end has no geometry and report that statement as `FindingKind::Fact`.
- Reader binding advances to `haecceity-pmi-read/17` for the changed findings and
  anonymous unit identities; the JSON schema is unchanged.
- Resolve anonymous attribute units by portable content, reusing or writing equal units in the destination. Replace retains
  auxiliary support shared with unread PMI, rebinding only equal replacement
  datums, and reports it as `WriteReport.retained_shared`.

- Upgrade repair R3: when the written PMI requires a newer AP242 edition, INTEGER
  representation items written as exactly integral REALs are written as INTEGERs, each
  reported; `UpgradeRepairKind` gains `R3IntegerLiteral`. NIST CTC-04 needs it.

## 0.4.6 (2026-11-03)

Upgrading from 0.4.5: recognition schema `/6`, fingerprints `/3`, the `haecceity.pmi/1` schema and the PMI reader string `haecceity-pmi-read/15` are unchanged.
- **Add mode keeps the file's own bytes (#185):** every Add write now keeps pre-existing carriers, usages, controls and presentation at their original ids. This reverses 0.4.5's Add-mode normalisation, which broke `datum_feature.WR2` when adding a datum to NIST CTC-01. Any Add write that would change an original entity fails atomically with `WriteError::AddPreservation`, which names the entities. That covers R1/R2 upgrade repairs and AP214 keyword rewrites; use Replace for those. Skipped normalisations are reported in `WriteReport.preserved_normalizations` as `legacy-text-rechunking`, `kept-usage-factoring`, `functional-sar-isolation` or `legacy-endpoint-retirement`.
- **Source callout positions (#183):** PMI writing accepts an optional `haecceity.presentation/1` companion: Rust/JSON `write_with_presentation`, Python `presentation=`, and CLI `--source-presentation` on `quiddity pmi write` (exactly one selected part) and `quiddity pmi json import`. The CLI flag exists only in json-import builds. `/1` adds the optional `Graphic.leader`; readers that validate against the 0.4.5 schema (`additionalProperties: false`) reject documents that use it. Without a companion, #183 changes nothing.
- **Notes layout (#184):** unplaced feature notes become their own leadered callouts, and the general-notes block moves clear of drawn ink. Written presentation changes for files with feature notes or a crowded notes position; four writer goldens changed (`pmi_gaps`, `pmi_gaps_gram`, `spool_fits_intent`, `assembly_plate_pin_intent`).
- **Reports:** `WriteReport` adds `presentation_warnings` (placed text edge-on or overlapping, and feature notes whose glyphs can't be drawn) and `preserved_normalizations`. The CLI `pmi write` report and the Python report gain both as optional keys; `pmi json import` adds `presentation_warnings`. Python `writer_findings` gains both categories.
- **Rust API:** `WriteError` gains `AddPreservation` and is not `#[non_exhaustive]`, so exhaustive matches need an arm. `json::presentation::Graphic` gains the pub field `leader` and is not `#[non_exhaustive]`, so struct literals must supply it.

### Added

- Notes blocks use actual projected strokes and row text cells, selecting the first clear downward offset instead of avoiding whole callout boxes. Feature-note extent matches frame placement.

- Generate individual leadered callouts for unplaced feature notes; keep the general-notes block clear of generated, source-placed, and kept file ink.

- Source callouts honour /1 text alignment, attach leaders to the box edge towards
  the tip, and refuse conflicting placements on a shared datum symbol. JSON CLI
  import accepts `--source-presentation` with xcaf requirement ids.

- Source placement requires the `json-import` and `presentation` features.
  The CLI source flag is hidden without `json-import`; builds without presentation
  drawing refuse source input clearly. Minimal builds retain their previous features.

- PMI writing accepts optional source callout planes, text positions and leader
  tips through Rust/JSON `write_with_presentation`, Python `presentation=`, and
  CLI `--source-presentation FILE`. Placed notes have their own note-linked
  callouts. Invalid placements fail atomically; edge-on text and overlaps warn
  without moving supplied positions. Saved views remain a later phase.
- `haecceity.presentation/1` adds optional `Graphic.leader` (a model-space point
  in millimetres). Old companions still read. `WriteReport` adds
  `presentation_warnings`; #183 changes no writer golden.

### Fixed

- Add upgrade refusals name the required repairs and entity ids, explain that
  Replace retains a part with no PMI, and warn that it re-authors existing PMI.
  Retained legacy aliases no longer generate classification certificates or gain
  checker exemptions; before/after checks retain their original findings. Reuse
  across representations sharing a context is limited to Add preservation.
  The CLI and Python reports carry `preserved_normalizations` records (`{id, normalization}`).
- **Add preserves original entity bytes:** every Add write keeps pre-existing
  carriers, usages, controls and presentation at their original ids. Add no longer
  retires legacy endpoint wrappers, isolates functional SARs or rechunks retained
  legacy text, superseding 0.4.5's normalization behavior. Skipped normalizations
  appear in `WriteReport.preserved_normalizations`; schema upgrades requiring entity
  repairs now fail atomically in Add (use Replace for those repairs).
- Adding a datum on a kept face or pattern emits a separate `.T.` `datum_feature`,
  fixing NIST CTC-01's `.F.` perpendicularity carrier (`datum_feature.WR2`). Only
  faces with kept usages get independent GISUs in new representations; uncovered
  faces use ordinary carriers. Pattern datums retain their member scope. Non-datum
  additions also get independent usages when safe reuse is impossible. Each narrow
  CAx-IF §5.1 exception names the actual aspect and preserved carrier in
  `WriteReport.geometry_carrier_exemptions`; unrelated source aspects are not exempt.
  Kept carriers are never promoted in any mode; datum leaves created in the same
  write remain reusable. No EXPRESS validation rule is exempted.

## 0.4.5 (2026-11-02)

Upgrading from 0.4.4: recognition schema `/6`, fingerprints `/3` and the `haecceity.pmi/1` schema are unchanged. The PMI reader string advances to `haecceity-pmi-read/15`. Semantic PMI reads as before, with two exceptions: the datum findings below, and aspects that 0.4.5 writes named `haecceity.feature/1`. Old files are unaffected by the second.
- **Writer (#181):** written STEP links PMI to geometry the way CAx-IF PMI v4.1 §5.1 and §6.5 recommend. Each face has one shape aspect, which every dimension and tolerance on it reuses, and datum features are referenced directly. Semantic values are unchanged, and OpenCascade reads every checked-in written golden as before. A narrow exemption covers two shared-carrier shapes that OpenCascade 7.9.3 and NIST SFA 5.41 misread in the strict form. They are reported in `WriteReport.geometry_carrier_exemptions`, which the CLI and Python report also show as an optional `geometry_carrier_exemptions` key. The thumbwheel golden also keeps one allow-listed presentation-only carrier.
- **Reader (#180):** a datum whose feature reaches no face is now an `Unresolved` finding. A Solid Edge re-export of NIST CTC-01 that loses datum B's feature is pinned as a fixture.
- **Recognition (#178, #179):** through holes with partly obstructed exits, and helical coil springs. The schema fields are additive, but existing records change on affected parts: spring wire faces lose their hole, boss and fillet records, and partly covered exits become `through`.
- **Rust API:** `Features` gains the public field `helical_springs` and is not `#[non_exhaustive]`, so struct literals must supply it (`..Default::default()` still works). `PHYSICAL_FAMILIES` now has 43 entries. New public types: `HelicalSpring`, `SpringTolerances`, `ExitObstruction`, `GeometryCarrierExemption`.

### Fixed

- **Datum features that resolve to no faces** are reported as `Unresolved` findings: `datum <L> feature resolves to no faces` when the feature is kept but reaches no face, and `datum <L> is not read: what establishes it does not resolve` when nothing establishes the datum (previously a Nonconformance, "datum <L> is established by neither a feature nor a target"; such a datum was not read before either). The Solid Edge 2026 re-export of NIST CTC-01 and the control it was made from are fixtures (`tests/fixtures/ap242/reexport/`). The re-export reports exactly datum B unresolved. Writer round trips are checked so that no datum becomes unresolved.
- PMI dimensions and tolerances reuse the face's existing shape aspect and GISU,
  including datum features (CAx-IF PMI v4.1 §5.1 / §6.5.1–2). Location endpoints no
  longer use faceless `SHAPE_ASPECT('DIMENSION')` wrappers. Multi-face features
  retain composites of shared per-face carriers so OCCT reads one GISU per face
  without violating IIRU UR2. Adding a datum to a kept ordinary feature specializes
  that carrier to `datum_feature`, reported in `rewritten`, preserving its id and usages.
  **Consumer note:** written STEP entity linking changes; semantic PMI values and
  `haecceity.pmi/1` are unchanged. Reader binding advances to `haecceity-pmi-read/15`:
  explicitly authored standalone members use `SHAPE_ASPECT.name='haecceity.feature/1'`
  so they remain features when shared as composition members. Old files read as before.
  Specialized areas, runouts, groups and zones keep their meaning; plain requirements
  share neutral geometry carriers instead. Complex neutral composites can gain a datum
  in place. Legacy endpoint wrappers are retired on Add; independent same-content
  features retain separate removal provenance. A second datum label on an already
  established feature is refused under `datum_feature.WR1`.
  Adding a datum to a kept pattern specializes the same group aspect to a datum
  feature. Without presentation, adding a datum and its own size keeps the §6.5.3
  combined dimension over the kept geometry carrier, preserving existing feature controls.
  For ambiguous shared controlled-pair and datum-target-support SARs that both
  OCCT 7.9.3 XCAF and NIST SFA 5.41 read as composition, retain private forwarding
  aspects under a narrow §5.1 exemption.
  `WriteReport.geometry_carrier_exemptions` and the optional CLI/Python report field
  list each actual exempt addition by structural condition and endpoint/carrier id.
  Datum-feature endpoints stay direct; semantic face/GISU uniqueness remains mandatory.
  The thumbwheel Add golden retains one explicitly allow-listed presentation-only
  carrier so XCAF preserves the internal-thread callout, while coalescing its other
  producer duplicates. The raw Specify input is unchanged.
  Specify ownership stamps (`specify-core:written:v1`) are deleted with removed records;
  haecceity does not reattach them. Specify's own Replace re-stamps newly emitted roots
  after the haecceity write (`specify-core-rust/src/writer.rs:784`, `src/provenance.rs:91`).

### Added

- Recognise complete round-wire helical coil springs from swept NURBS tubes and connected cylinder/torus approximations. The optional `helical_springs` / `HelicalSpring` record supplies a file-space axis, hand, wire/mean/outer/inner diameters, physical free length, measured total coils, pitch, end type and exact claimed faces. Active coils remain null with an explicit basis when inactive ends are unproved; rate is never inferred. Spring claims suppress individual wire hole/boss/fillet callouts. Draftwright consumers can dimension free length and outer diameter on a simplified spring view and populate a data table from the record. Recognition schema 6 and fingerprint format 3 are unchanged for this additive family; Python recognition JSON exposes the same record.

- **Partially obstructed hole exits:** bores spanning their local wall now report
  `bottom: "through"` when a planar partial cap leaves part of the exit open.
  Optional `exit_obstructions` on hole records (also in pattern members) names
  each mouth, its covering face indices and approximate covered-area fraction.
  Full caps retain blind classifications; undecidable geometry remains `unknown`.
  Consumers should re-recognise affected parts, draw THRU and warn about the
  obstruction. Recognition schema `/6` and fingerprints `/3` are unchanged: the
  diagnostic field is additive, omitted when empty, and excluded from fingerprints.
  Rust `HoleRecord` literals must supply `exit_obstructions` (normally `Vec::new()`).

## 0.4.4 (2026-11-01)

Upgrading from 0.4.3: recognition schema `/6`, fingerprints `/3`, the `haecceity.pmi/1` schema and the PMI reader string `haecceity-pmi-read/14` are unchanged, so semantic PMI reads as in 0.4.3. STEP writing changes only for parts with threads. Presentation JSON gains the optional fields below, including for files without threads.
- **Thread callouts (#175):** written presentation now includes internal and external thread callouts (stated pitch, class and depth, or THRU) in a stack local to the feature, with any controls on that thread. Thread-free writes are unchanged.
- **Presentation JSON:** `haecceity.presentation/1` gains two optional fields so a host can redraw text in its own font. `polyline_roles` is per graphic. `cell_box` is per text placement: it appears on read file text when the file states a planar extent and a known alignment, and on generated text. Older documents still read. Readers that validate against the 0.4.3 schema (`additionalProperties: false`), or haecceity 0.4.3's JSON import, will reject the new fields. The Python package's schema copy is updated.
- **API note:** the Rust structs `json::presentation::Graphic` (`polyline_roles`), `json::presentation::TextPlacement` (`cell_box`) and `presentation::Callout` (`frame_strokes`, `text_symbols`, `cell_boxes`) gain public fields and are not `#[non_exhaustive]`. Code that builds them as struct literals must add the new fields; code that only reads them is unaffected. New public items: the function `presentation::thread` and the enum `json::presentation::PolylineRole` (not `#[non_exhaustive]`).

### Added

- Generate internal/external thread callouts with stated pitch, class and depth (or THRU), in feature-local stacks. Presentation JSON adds optional polyline roles and text cell boxes for host-font rendering; older documents remain readable. Five feature-on STEP goldens gain thread graphics: `thread_replaced`, `assembly_plate_pin_intent`, `editor_assembly_pin_alone`, `string_post_tapped_intent`, and `thumbwheel_thread_knurl_intent`; their XCAF captures are refreshed. Thread-free writes and feature-off goldens are unchanged.

## 0.4.3 (2026-11-01)

Upgrading from 0.4.2: recognition schema `/6`, fingerprints `/3` and the `haecceity.pmi/1` schema are unchanged; only files whose datum features have several constituents read differently.
- **Datum constituents (#173):** a face aspect composing a datum feature maps to the whole datum only when it is the datum's whole face set. Constituents of a multi-face datum (e.g. three separately sized lands) keep their own features and dimensions; the datum still holds all faces. Single-constituent datums (NIST STC10's seven folds, the Solid Edge CTC-01 re-export) read as in 0.4.2. Specify can drop its temporary LM10UU writer adjustment.
- **Bounded STEP strings (#172):** strings the writer generates are at most 8192 encoded bytes, so OpenCascade can read written files (NIST STC-10 failed before). Long descriptive values, including haecceity's JSON item-id map, are written as ordered lists of text chunks; legacy single strings still read. Readers of haecceity's ordering property or descriptive text outside haecceity must join the chunks in list order. Strings carried unchanged from the input are written as they are, with a non-fatal `long_strings` warning. Generated names, identifiers and fallback product/header names longer than the bound are now explicit errors (never truncated), and a generated note graphic whose wording exceeds it is named `General notes` (the full text stays in the chunked descriptive items). **API note:** both Rust `WriteReport`s (`#[non_exhaustive]`) gain `long_strings: Vec<LongStringWarning>` (`record`, `encoded_bytes`, `byte_offset`); the new public const `pmi::write::MAX_STRING_LITERAL_BYTES` is 8192; report JSON carries `long_strings` only when there are warnings.
- **Presentation (#171):** generated size callouts sit above their feature control frames in one annotation plane, and saved-view packing reserves label ink, so callouts no longer overlap. Written PMI graphics change accordingly.
- **PMI reader string:** changes from `haecceity-pmi-read/13` to `haecceity-pmi-read/14`.

### Fixed

- A plain face aspect composing a datum feature aliases the datum only when its face
  set equals the whole datum feature's. Constituents of a multi-land datum retain
  separate features and size dimensions; the datum still collects all faces once.
  Single-constituent datum features, all-around groups and per-member datum groups
  retain their existing semantics. **Consumers:** legacy PMI reader binding advances
  to `haecceity-pmi-read/14`; re-read bound PMI documents. Specify can remove its
  workaround for the three independent Ø19 sizes on LM10UU's datum A lands.
- STEP PMI writes bound generated encoded string literals to 8192 bytes, preventing
  OpenCascade's scanner overflow on NIST STC-10. Long descriptive values,
  including JSON item-id maps, UDA payloads and notes, use ordered compound/list
  representation items of text chunks; legacy single-string values still read.
  **Consumer note:** readers of haecceity's ordering property or descriptive text
  must concatenate marked chunks in list order. Semantic JSON is unchanged.
  Generated indivisible oversized names/identifiers are now explicit errors.
  Retained source/header/presentation text is preserved with non-fatal
  `long_strings` warnings naming the record and encoded length; both PMI and
  B-rep write reports expose the warnings (CLI and Python reports include them).
  Source product labels are preserved by B-rep writes; newly generated fallback
  product/header names remain bounded. Add also rechunks producer-owned legacy
  descriptive metadata at its original ids, preserving links and decoded values.
  **API note:** both Rust write reports gain `long_strings` (`LongStringWarning`), and
  `pmi::write::MAX_STRING_LITERAL_BYTES` is public; optional report JSON
  adds that field only when warnings exist. Existing semantic JSON is unchanged.
- Keep generated size callouts above their feature control frames in one annotation
  plane, and reserve plain label ink in saved-view packing to prevent overlapping
  callouts without loosening feature-distance or spindle ladder drift limits.

## 0.4.2 (2026-11-01)

Upgrading from 0.4.1: recognition schema `/6` and fingerprints `/3` are unchanged.
- **Recognition (#157, #159, #160):** turned steps on stock with proved spanner flats are kept, interrupted coaxial torus fillets are grouped, and chamfer/angled-step corners are omitted unless proven. At your next pin, affected parts' fillet records renumber their run-local ids where interrupted arcs merge (64 groups in the corpus), some `corner` values become null where they could not be proven, and turned parts with flats gain their turned steps.
- **PMI reading (#168):** strictly reversed dimension limits and signed deviations are read swapped, with a non-fatal finding, instead of refusing the dimension. Plain face aspects composing a datum feature resolve to that datum feature. On NIST STC10 seven duplicate features fold into their datum features (173 → 166), with references re-indexed.
- **PMI identifiers and zones (#170):** duplicate or empty source identifiers no longer abort the JSON read (NIST STC06 and STC09 now export); repeated ids fall back to content-derived JSON ids, with a non-fatal finding. Each `haecceity.pmi/1` item gains an optional `identifier` carrying the file's characteristic number, duplicates included. Update closed-object schemas for this additive field (the Python schema mirror includes it). Rust struct literals of `json::Semantic` and JSON-enabled `PartIdentifiers` need the new `identifiers` / `json_identifiers` fields. An exporter's runout zone with no angle on a non-runout tolerance recovers its stated zone form, with a finding.
- **PMI reader string:** changes from `haecceity-pmi-read/11` to `haecceity-pmi-read/13` (the `/12` step in #168 was never released).

### Fixed

- PMI JSON reads no longer abort on duplicate or empty source identifiers. Unique wire
  ids fall back to content identities, and non-fatal findings retain the affected STEP
  instances and identifier values. Optional per-item `identifier` fields carry source
  characteristic numbers, including duplicates, independently of reference `id` fields.
  **Consumers:** update closed-object schemas for this additive `haecceity.pmi/1` field;
  resolve references by `id`. The Python schema mirror includes the addition.
  Rust `json::Semantic` gains `identifiers`; JSON-enabled `PartIdentifiers` gains
  `json_identifiers` for round-trip source metadata, so struct literals need those fields.
- Recover an explicitly stated diameter/plain zone on a non-runout tolerance when an
  exporter supplies a runout-zone definition without its required orientation. Report
  the nonconformance; refuse when the missing orientation determines the zone's meaning.
  Legacy PMI read binding `/13` identifies the additional source-identifier findings.

- For #157, #159, #160, retain turned steps on stock with proved spanner flats,
  group interrupted coaxial torus fillets with exact defining faces, and omit
  chamfer/angled-step corners unless their wedge is consistent at published
  precision and has no material interior, retaining correct boundary-touching corners. Recognition /6 and fingerprints /3 are unchanged.
  **At your next pin:** affected parts' fillet records renumber their run-local ids where
  interrupted arcs merge (64 groups in the corpus), and some `corner` values become null
  where they could not be proven. Turned parts with flats gain their turned steps.
- PMI import repairs strictly reversed dimension limits and signed deviations with
  a non-fatal nonconformance finding identifying the source instances. Equal bounds
  and reversals whose nominal lies outside the corrected absolute limits remain refused.
- Plain face aspects composing an indivisible datum feature retain the owning feature
  identity when referenced by tolerances, properties or presentation; their faces are
  collected once. All-around groups and per-member datum groups keep their semantics.
  Legacy PMI reader binding `/12` identifies the corrected output.

## 0.4.1 (2026-10-31)

Upgrading from 0.4.0: recognition schema `/6` and fingerprints `/3` are unchanged, and successful recognition output is byte-identical.
- **Panic isolation (#161):** a panicking family no longer aborts the run. Incomplete documents add optional `failures` and `complete: false`.
- **Presentation:** text placements carry optional `stroked`; generated general notes are one numbered GENERAL NOTES block beside the part; regenerated ladders and datum flags sit by their features again; generated presentations gain one view per annotation plane. Feature-on (written PMI) graphics change accordingly.
- **Callout reading (#166):** `PmiRead.callouts` lists decoded graphical PMI annotations and their semantic links.
- **API note:** `haecceity::pmi::PmiRead` gains the public field `callouts`; code that builds `PmiRead` with a struct literal must add it. Code that receives it from `pmi::read` is unaffected.
- **AP214:** files with FreeCAD's `PRODUCT_TYPE` now take PMI (pzfreo/specify-core#89), with each keyword rewrite reported in `edition_rewrites`.

### Added

- Haecceity `PmiRead.callouts` lists decoded graphical PMI annotations and every
  DMIA semantic link, including unresolved definitions, independently of the existing
  presentation accounting count. Links use part-qualified model ids and follow JSON
  transport ordering; note callout reading remains compatible.

### Fixed

- Generated part notes share one numbered GENERAL NOTES block in JSON and STEP,
  retaining each requirement's semantic link and the bounds-relative placement.
- Regenerated PMI uses measured, compact dimension ladders and reserves datum
  flags before labels. Saved-view packing keeps labels near their features and
  text placements use the actual stroke transform, including clipped short spans.
  Written linear ladders share the compact ink spacing and retain seven-view clearance.
- For pzfreo/specify-core#89, write PMI into legacy AP214 files containing
  `PRODUCT_TYPE`, changing only that keyword to `PRODUCT_RELATED_PRODUCT_CATEGORY`
  and reporting each edition rewrite with its instance id and entity names.
- For #161, isolate panicking recognition families and block their dependents while
  preserving independent results. Incomplete recognition/6 and evidence/1 documents
  add optional `failures` and `complete: false`; successful output is unchanged.
- Haecceity presentation v1 adds optional per-text `stroked` metadata, avoiding
  duplicate generated labels, and orthographic views for generated annotation planes.
  Generated general notes now form a bounds-relative column two capital heights
  beside the part; written STEP notes use the same placement rule.

## 0.4.0 (2026-10-31)

Upgrading from 0.2.8: recognition schema `/6` and fingerprints `/3` are unchanged, and existing CLI output is unchanged.
- **Version jump:** the crates move from 0.2.8 to 0.4.0 so that they share one version with the new `quiddity` Python wheel, which replaces Python quiddity 0.3.x on PyPI. There is no 0.3.
- **Python:** `pip install quiddity` now gives the Rust-built wheel: a file-based API (STEP path or bytes in, JSON out) for CPython 3.11+. It does not take build123d/OCP shapes; keep the old API with `pip install "quiddity<0.4"`. See [docs/python.md](docs/python.md).
- **New:** `quiddity-rust/evidence/1` and `quiddity evidence`, and `quiddity::dimensioning` (#141 slice 1).

### Fixed

- Haecceity presentation surface-finish values now use the stated Decimal and unit,
  avoiding float noise such as `10.400000000000002` for `10.4` µm. Non-micrometre
  units are explicit; precision is retained in face symbols and general notes.
- Make the complete dimension prefix policy explicit and exhaustively tested:
  spherical `SR`/`S⌀`, circular and toroidal `R`/`⌀`, with no invented torus prefix
  (ISO 129-1:2018 §§7.2–7.4). Existing prefix output is unchanged.

### Added

- Python `pmi.write(..., report=True)` returns `(bytes, dict)` with verification
  differences, input/output reader findings, writer diagnostics and instance counts.
- The wheel now targets `abi3-py311` and CPython 3.11+, with CI smoke coverage on
  3.11 for all five platforms and on the newest CPython for Linux x86_64.
- In-process Python PMI interchange: STEP path/bytes plus a PMI dict/JSON string
  produce verified AP242 STEP bytes without temporary files. PMI/presentation reads
  return dicts, named/index anchors are selectable, `PmiError` preserves reasons and
  available findings, and both JSON Schemas ship as dicts and package resources.
  This replaces the provisional Python CLI-path wrappers; recognition is unchanged.
- A dependency-free `quiddity` 0.4.0 Python wheel (`crates/quiddity-py`), using
  PyO3 abi3 for CPython 3.11+, with STEP path/byte recognition, evidence, anchors,
  fingerprints, correspondence, capabilities, verified PMI JSON import/export,
  and the shared Rust CLI. This replaces the Python 0.3.11 API; see `docs/python.md`.
- Additive `quiddity-rust/evidence/1` JSON with records, defining/constituent,
  instance and host faces, source STEP identities and reconciliation candidates;
  `quiddity evidence <step> [--framed]`, `fingerprints` and `capabilities` commands.
- Python smoke/corpus tests and a five-platform wheel/sdist workflow. A published GitHub
  release (or a manual dispatch) publishes to PyPI after checking that the tag, wheel
  and crate versions agree; pushes never publish.
- Public `presentation::size_prefix` for drawing clients, and
  `presentation::label_lines_with_width` for independent, unpadded per-line geometry
  with caller-supplied ink widths. Existing padded labels retain their geometry.
- For #141, add `quiddity::dimensioning`: shared, view-independent requirements for
  prismatic holes, patterns and plane levels, with face-derived ids, datum origins,
  tolerance-aware consolidation and explicit conveyance/reference relationships.
  Step heights and tied shoulders replace raw interior plane intervals; later-slice
  feature planes and turned envelopes are explicitly deferred.

## 0.2.8 (2026-10-31)

Upgrading from 0.2.7: recognition schema `/6` and fingerprints `/3` are unchanged.
- **Feature split:** `json` is now serialise-only (PMI and presentation export). Use the new `json-import` for parsing, validation, the schemas and JSON → STEP. The CLI's `pmi json` commands need `--features json-import`.
- **Mass units:** both writers now write gram and milligram as conversion-based units of the SI kilogram (CAx-IF UDA Annex C.1), so written material densities change form. Old files still read.
- **OCCT densities:** the reader repairs OCCT's mass³·length² density and its untyped density value, with findings.
- **Presentation JSON** gains optional text placement, planes, graphic ids and saved views.

### Changed

- For #142, the `json` feature is now serialise-only (export of `haecceity.pmi/1` and `haecceity.presentation/1`, and id assignment). The new `json-import` feature adds parsing, validation, the packaged schemas and the JSON → STEP path. The CLI requires `json-import`. This keeps WASM consumers small.

### Fixed

- For #142, read OCCT's exact two-factor mass³ × length² material density as
  mass/length³, and tolerate its untyped REAL density value, reporting each repair.
  Other wrong dimensions remain refused. Writing emits the practice's typed
  density measure and correct exponents with conversion-based gram.

- For #142, encode integer/exponent Decimal spellings as valid STEP REALs while
  restoring their stated JSON text, including density exponents. Ordinary CLI
  verification accepts the required REAL spelling while retaining legal precision. Invalid density
  dimensions produce a finding. Both writers define gram/milligram as conversion-based
  units of SI kilogram per CAx-IF UDA Annex C.1/C.4.2; only affected mass-unit goldens change.
  Compact producer ordering metadata omits native defaults and uses ordinal references.
  Haecceity `json` now serializes without schemas/import; `json-import` adds those APIs,
  and the CLI requires `json-import`. Both crate levels use the same feature split.

- For #142, presentation JSON adds optional text placements, annotation planes,
  graphic ids and saved-view memberships while retaining schema `/1`. Datum-feature
  graphics also link to their owning datum, preserving feature aliases. Native
  text/placeholder positions and generated text metadata retain model-space placement.

- For #142, PMI JSON imports preserve stated target placement/direction decimals,
  including distinct tokens for equal REAL values. Dimension/tolerance-owned notes
  use direct AP242 characterized-item properties, upgrading edition 1 JSON writes
  to edition 4. Validation now shares geometry-independent writer refusals with import.

## 0.2.7 (2026-10-31)

Upgrading from 0.2.6: recognition schema `/6` and fingerprints `/3` are unchanged, and so is semantic PMI written by default builds. Changes:
- **New opt-in `json` feature:** PMI as JSON (`haecceity.pmi/1`, with the companion `haecceity.presentation/1`), JSON Schemas, and the `quiddity pmi json` CLI (build with `--features json`).
- **Presentation (on by default):** single-line dimension deviations are now drawn as `+upper/lower` (ISO 129-1:2004 §6.2); blank note lines draw no curve; the general-notes block and frame/diameter callouts are placed clear of each other in projected views. Written callout graphics therefore differ from 0.2.6.
- **New public API:** font-width-driven notation geometry (control frames, symbols, labels, surface texture, removal marks) and ordered fit-class lists, for drawing renderers.

### Added

- For #142, opt-in `json` exposes versioned AP242 semantic PMI and As Drawn/generated
  presentation JSON, packaged JSON Schemas, stable requirement ids and face-name/support
  anchors, plus `pmi json export`, `import`, `validate` and `presentation` CLI commands.
  V1 references use item ids; fallback ids derive from content. JSON writes preserve
  collection order, support projections, notes and attribute fields, keep foreign
  graphics for surviving requirements, and verify every item's id and content on read-back.
  JSON writes retain the existing AP242 refusals;
  complete source STEP closure remains blocked on the documented writer/source cases.

- For Draftwright #258/#269, public font-width-driven control frames, labels and surface
  texture symbols, GD&T symbol geometry/lookup, ISO 1302 removal marks and ordered fit-table
  discovery constants. Existing Hershey wrappers retain their sizing.

### Fixed

- Single-line asymmetric dimension bands now separate upper/lower deviations with `/`
  (ISO 129-1:2004 §6.2); diameter text retains `⌀`. ISO 129-1:2018 §6.2 drawing presentation
  uses stacked deviations or an ISO code; the README distinguishes that from plain text.
- Blank and whitespace-only general-note rows retain spacing without emitting empty
  tessellated curve sets. Specify can remove its `(blank)` workaround.

- Frame/diameter placement checks principal/isometric projections and uses corner-offset
  end-on frames for axial tolerances. The three Specify samples have no transverse stroke
  crossings between frames/diameters in all seven views; worst readable label/leader
  clearance is 0.391918359 mm (spindle). Measured witnesses and short-leader bounds remain.
- Correct stale optional-NIST tolerance-relation refusal pins against read/replace/read:
  FTC-08 retains all six relations; FTC-09 still loses dependent endpoints of refused groups.
  The writer already emits composite, precedence and simultaneity relationships.

## 0.2.6 (2026-10-30)

Upgrading from 0.2.5: recognition schema `/6` and fingerprints `/3` are unchanged. haecceity's
PMI writer now adds a tessellated callout (annotation plane, one semantic association) for every
dimension and tolerance it writes, ISO 1302 symbols for face surface textures, and one
`General notes` callout for part settings; build without the `presentation` feature for
semantic-only output. Written semantic PMI also changes shape: multi-face aspects are
`COMPOSITE_SHAPE_ASPECT`, location dimensions reference their own aspects rather than datum
features, and with presentation on a datum feature that is also a size is written as separate
`DATUM_FEATURE` and `DIMENSIONAL_SIZE`. Readers that key on face supports (as Specify does) are
unaffected; readers that key on entity structure should re-check. Files with no PMI written are
byte-identical. `PmiRead.identifiers` exposes each requirement's `id_attribute`.

### Added

- For draftwright-rust#254 and pzfreo/quiddity-rust#135, haecceity's PMI reader exposes
  each requirement's own AP242 `id_attribute` text in `PmiRead.identifiers`, parallel to
  provenance. Dimensions, tolerances, datums, surface textures (including part defaults),
  threads, knurls and other supported carriers retain their ids; duplicate attributes
  produce a finding instead of selecting a value. Lossless append preserves imported ids.

- For #137, default-on `haecceity::presentation` shares Draftwright's requirement notation,
  frame/symbol geometry and Hershey single-stroke lettering. Every newly written dimension and
  geometric tolerance has a styled tessellated callout, an annotation plane and one semantic
  association per callout in the part's shared presentation path. No-PMI bytes and appended
  foreign presentation are preserved. Planes sit beside their features with part-scaled text
  and a short deterministic stagger; linear dimensions have two measured witnesses,
  extension lines and arrowed dimension lines, shortest first on outward ladders in one
  shared plane per direction/side, with principal/isometric projection clearance.
  Multi-face aspects are composite; single-face datums own their GISUs as plain aspects.
  Locations use their own non-datum references. Datum
  leaders start inside their faces in planes containing the outward normal. A physical
  text-height floor and feature-scaled frame offsets improve fit-view legibility.
  Names carry full requirement notation; the notes block uses the tree title `General notes`
  while retaining its full drawn wording, and clears every callout’s complete drawn extent
  in principal/isometric projections. The feature
  can be disabled for semantic-only output. Face-specific surface textures get ISO 1302
  symbols, and written material, defaults, process settings and indexed general notes get
  one property-linked notes block per part. Shared wording/geometry comes from Draftwright;
  existing foreign requirements are not restated.

## 0.2.5 (2026-10-30)

Upgrading from 0.2.4: the schema stays `quiddity-rust/recognition/6` and fingerprints `/3`. A boss's
`height` (and its free-end `location`) now includes its own convex end chamfers and rounds, so
chamfered or rounded bosses report longer than before; a plate whose edges are chamfered or filleted
stays a plate; turned fillets on the inside of a corner now say `side: concave`. Fingerprint values
of affected bosses and plates change within `/3`.

### Fixed

- For #134, boss height and free-end location include adjoining proved end chamfers
  and rounds. Plate coverage and centres include the orthogonal projections of
  adjacent convex edge treatments, preserving real supporting plates under trimming
  without changing recognition thresholds. Supporting boss/plate fingerprints carry
  across those edits; matched plate skins seed face correspondence by their real
  planes. Genuine shaft shortening, plate thinning/removal and flat movement remain
  visible. Recognition schema `/6` and fingerprint format `/3` are unchanged; affected
  fingerprint values intentionally change within `/3`, as for #71 and #92. Saved
  `/3` fingerprints compared against new runs show height/position "adapted" on
  bosses with end treatments. End treatments require a convex end junction and
  boss-relative size bounds; concave turned fillets now report their actual side.

## 0.2.4 (2026-10-29)

Upgrading from 0.2.3: recognition and its schema (`quiddity-rust/recognition/6`, fingerprints
`/3`) are unchanged. Only haecceity's PMI writer changes: adding PMI to a file with location
dimensions now writes, where it was refused.

### Fixed

- haecceity: PMI added beside a file's location dimensions no longer breaks
  `item_identified_representation_usage.UR1`. A `dimensional_location` relating the feature it
  is measured from is not a composition of that feature, so the feature's usage is shared; and a
  face the file already identifies keeps its one usage whichever new feature would own it
  (#132, for pzfreo/specify-core-rust#63).

## 0.2.3 (2026-10-29)

Upgrading from 0.2.2: the schema stays `quiddity-rust/recognition/6` and fingerprints `/3`.
Three families are new (`turned_bodies`, `face_grooves`, `cylindrical_profiles`), so faces that
were unexplained now belong to records. Concave inside rounds are now `fillets` with
`side: concave`, and some former `blends` become concave fillets (#127). On a turned body,
a full-length OD cylinder is no longer reported as a `boss` (#123). Consumers that list every
family, or that expect the OD of a turned part as a boss, need updating.

### Added

- For #123, `turned_bodies` classifies complete analytic solids of revolution in
  any direction, including single-diameter parts, with OD, length, bores and an
  ordered meridian profile. Body records co-own every face with existing features;
  only a nearly full-length OD boss is suppressed on a classified body.
- For #123, `face_grooves` recognises annular recesses in planar faces with coaxial
  conical or cylindrical walls, in any axis direction and on prismatic hosts too.
  Records give rim diameters, depth, each wall angle and all floor/wall/treatment faces.
  Existing claims, including `annular_grooves`, retain precedence. The 608ZZ has two
  grooves, measured at the rim as ⌀18.5/⌀13 × 0.25 with approximately 45° walls.
  Recognition schema `/6` and fingerprint format `/3` are unchanged.

- For #127, `cylindrical_profiles` recognises otherwise unclaimed convex and concave
  cylindrical profile surfaces under 180° in any direction, with radius, axis, axis
  point, side, sweep and defining faces. Split patches of one connected surface share
  one record. Holes, bores, proved edge rounds and existing feature claims are excluded;
  concave radii below `min(2 mm, 5% of the smallest part-box dimension)` remain available
  for inside-round recognition. CTC-05's four R203.2 surfaces now carry profile records.
  Recognition schema `/6` and fingerprint format `/3` are unchanged.

### Changed

- For #127, recognise proved straight inside rounds as fillets with `side: concave`,
  including tangent cylindrical walls and spherical corner caps shared with straight or
  toroidal rounds. Preserve existing feature claims and the 135° edge-round limit.

## 0.2.2 (2026-10-28)

Upgrading from 0.2.1: the schema stays `quiddity-rust/recognition/6` and fingerprints `/3`, but
recognition output changes for two rules, so saved fingerprints of the affected holes and rounds
change. Holes: a near-side step deeper than 1.0 mm is now a counterbore, not a spotface, and a new
optional `outer_steps` field carries extra counterbore-class steps (#118). Rounds: straight convex
rounds between tangent walls are fillets at any wall angle and direction, so many former `blends`
become `fillets`, and a few false fillets are no longer fillets (#120). Rust code that builds
`HoleRecord` literals needs `outer_steps: Vec::new()`. The optional `f3d` feature is new and off by
default.

### Added

- Optional `f3d` feature in haecceity and quiddity: read visible Fusion solid geometry
  through cadmpeg 0.6.7, including placements, and use it for recognition, correspondence,
  parts, the JSON-lines service and new AP242 export with `brep --pmi`. Fusion has no imported
  PMI; `pmi read` returns an empty document and `pmi write` requires STEP input.

### Changed

- A near-side hole step is a spotface only at depth <= 1.0 mm and depth < 0.2 times
  its diameter, using the published rounded measurements; deeper functional recesses
  are counterbores. For #118. `cbore` keeps the innermost counterbore-class step;
  optional `outer_steps` retains all larger counterbore-class steps as `{diameter,
  depth}`, outermost first, and is absent when empty. Each depth is that cylinder's
  own mouth-to-floor span, not cumulative from the hole opening. Hole patterns and
  publication retain these steps and all their defining faces. Rust `HoleRecord`
  literals need `outer_steps: Vec::new()` when absent. Recognition schema `/6` and
  fingerprint format `/3` stay unchanged; affected hole fingerprints change traits
  and sizes, including outer-step count and paired dimensions within v3.

- For #120, a straight constant-radius convex round between two tangent walls is a fillet
  at any wall angle and in any direction, including drafted cast walls. Its cylindrical sweep
  must match 180° minus the interior wall angle within 0.5°;
  concave rounds and bores remain excluded. Oblique fillets carry unit-vector axes.
  Sweeps above 135° remain groove/slot full-round bottoms rather than edge fillets.
  Only tangent walls compete as supports; non-tangent transverse cut/end planes do not
  remove an otherwise proved round. Recognition schema 6 and fingerprint format 3 are unchanged.
  Whole-body classifications such as thin-wall and sheet-metal bodies retain their
  existing co-ownership of faces when a round becomes a fillet.
  Sheet-metal bend skins previously misread as fillets by the axis-aligned path's missing
  tangency check are no longer fillets; their sheet-metal classification remains.
  NIST CTC-05's four R203.2 cylinders with grossly non-tangent walls are also no longer
  fillets. CGB243 face 196, an R6 half-round with a 180-degree sweep, is no longer a
  fillet: it exceeds the 135-degree edge-round cap and remains unexplained.
  Support tangency respects the STEP file's modelling precision, bounded below
  by the kernel coordinate floor. Accepted defining claims take precedence over new
  fillets, retaining the existing gusset and circular-pattern claims on rounded faces.

### Fixed

- Recognition no longer panics on disconnected pocket wall cycles or narrow pad tops;
  wall roles use measured geometry and refused discovery evidence remains visible in documents.

## 0.2.1 (2026-10-27)

Upgrading from 0.2.0: as for 0.2.1-alpha.1 below. Upgrading from 0.2.1-alpha.1: no library
change; the schema stays `quiddity-rust/recognition/6` and fingerprints `/3`.

- **Snapshot tool in Rust; leaner CI.** `tools/rust_snapshot.py` is replaced by the unpublished
  workspace crate `snapshot-tool` (`cargo run -p snapshot-tool --release -- [--check | --diff REF]`),
  with the same provenance, clean-tree and CI rules. CI no longer replays the snapshots before the
  shards: the Linux shards record what they verify and one job checks coverage and provenance.
  Port-era and duplicated test work is removed (caller-space comparisons, recognition of
  `captured/` fixtures in the transform and publication sweeps, 4,200 legacy per-function corpus
  replays, repeated unmoved readings). Pull requests run the full suite on Linux and only the
  float-sensitive pins on macOS; main, manual runs and `release*` PRs run the full macOS suite.

## 0.2.1-alpha.1 (2026-10-26)

Upgrading from 0.2.0: the schema stays `quiddity-rust/recognition/6` and fingerprints `/3`.

- **New family:** `rectangular_through_notches`. Readers that list families must accept it.
- **`haecceity::step::StepError` has a new `Limit` variant.** The enum is exhaustive, so a
  `match` on it needs an arm for `Limit`.
- **Malformed assemblies are refused whole.** An assembly cycle or nesting past depth 64
  refuses the file instead of returning a partial part.
- **Re-recognised records change fingerprints:** CTC-01's notches, rounded V-channels and
  polygonal boss caps, and the 14 files whose frame changes (below).

- **CTC-01's last unexplained faces (for #100).** `v_channels` also proves a rounded
  trough: two rectangular flanks joined by one concave cylinder tangent to both, with
  `trough_radius` and `depth`/`at` from the flanks' intersection; sharp-trough records are
  unchanged. New `rectangular_through_notches` records a U cut through a recognised plate's
  edge: bottom and two facing side walls each spanning exactly the slab on the plate faces'
  outer loops, sharp or equally rounded concave corners, and convex mouths on one outward
  plane; corner rounds stay blends, and a full-span channel keeps its walls. A polygonal
  boss claims its consulted free-end cap when it lies within the side ring. Schema stays
  recognition `/6`, fingerprints `/3`; boss fingerprints change faces, centroid and
  adjacency. CTC-01 face accounting is now 97 feature, 20 body, 0 unexplained (was
  90/20/7): flanks 11/13/15/17 are `v_channels/0,1`, notch walls 31–41 are
  `rectangular_through_notches/0,1` (31, 35, 37, 41 keep their step-level evidence too),
  and 104 joins `polygonal_bosses/0`. The synthetic fixture `plate_edge_notches.step` is
  generated by `tools/make_plate_edge_notches_fixture.py`. A notch is dropped with its plate
  when reconciliation rejects that plate.

- **haecceity refuses malformed and hostile STEP instead of panicking (for #52).**
  Library code no longer `unwrap`s, `expect`s, `panic!`s or reaches `unreachable!`
  except at a site with a targeted `allow` stating its invariant (clippy enforces it);
  the rest became typed refusals or fallbacks. Recursive and input-sized read paths
  are bounded (`haecceity::step::limits`; new `StepError::Limit`): surface-curve
  wrappers 16 deep (a cyclic chain used to hang), assembly depth 64 (now refused rather
  than cut off), 100 000 instances, 500 000 faces, 10 000 edges per bound, knot vectors
  no longer expanded past their pole count, PMI shape aspects 16 deep, and an iterative
  Douglas–Peucker. An assembly cycle or nesting past depth 64 now refuses the whole file
  where it used to return a partial part. Face integrals past 2^20 panels are left
  undetermined rather than coarsened. No fixture or corpus file hits a bound.
  `tests/robustness.rs` reads hostile files on a 1 MiB stack and sweeps truncated and
  byte-flipped fixtures, querying (mesh, mass, HLR) the mutants that still read.
- **Oracle ledger (for #52).** `crates/haecceity/tests/oracle_ledger.json` records,
  per kernel query, the cases agreed with each independent reference, the pinned
  differences by verdict and the deferred ones with what they wait on; its test fails
  when an agreed count falls or a deferral disappears unresolved.

- **A part's roll follows its own outline (for #91).** The frame vote still settles the
  leading line, but a less-voted basis about that line now sets the roll when the box around
  the material (every edge's sampled points) is more than 1e-4 smaller; an equal vote keeps
  the file-axis tie rule, and the box never reads the file's axes, so a rigid motion still
  carries the frame. Of 2,959 corpus and fixture STEP files, 14 change frame:
  `golden_oriented_slots` and its five captures (slots 14 votes to the plate's 6, box 0.53)
  and the 17-degree slotted assembly's four captures (10 to 8, box 0.44) return to the
  plate's file axes, so each slot claims all four walls and the plate faces are body;
  cgb241 and its capture return to file axes (20 to 18, box 0.94), so face 47 is again a
  convex R23 blend (its walls' normals are 92.06 degrees apart) and the two oblique-plane
  step levels go; cgb217 turns to the 13.07-degree set of its cross bores and largest walls
  (93 votes, box 0.80 of the 45-degree set's), so none of its sixteen R1 rounds runs along
  an axis and all are blends, with no tilted fillets; its cross bores now lie on frame axes,
  so the `InteriorVoidRefusal` over faces [26, 28, 41] (an incomplete two-wall sampled
  component in the 45-degree grid) is no longer emitted. Schema stays recognition `/6`,
  fingerprints `/3`; fingerprints of the re-recognised records on those parts change.

## 0.2.0 (2026-10-26)

Upgrading from 0.1.1: recognition schema 6 and the API changes in 0.2.0-alpha.1 and
0.2.0-alpha.2 below. Re-recognise rather than reuse 0.1.1 output.

Upgrading from 0.2.0-alpha.2: no schema or API break. The schema stays
`quiddity-rust/recognition/6` and fingerprints `/3`.

- **New families:** `annular_grooves`, `semicircular_blind_slots` and `v_channels`. Readers that
  list families must accept them.
- **More faces claimed:** drill-point holes claim their tip cones and rectangular slots their end
  walls, so those records' fingerprint values change; `quiddity correspond` pairs them.
- **Face accounting** gains the body reasons `plate_edge` and `stock_wall`, and blended box
  corners now count as stock (CTC-01: 86/0/31 feature/body/unexplained becomes 90/20/7).
- **Pockets** gain `rectangular_boundary`, which defaults to false when absent.

- **Conservative stock-wall support (for #100).** Plate edges also check parallel
  walls outside their slab over the same run, so a step shoulder beside a thin
  plate strip remains unexplained. Interior stock walls must be perpendicular to
  the plate and have complete, perpendicular original-stock boundary edges along
  their run and height; parallel cut ends and walls borrowing two stock end caps
  abstain. Walls entirely on an outward envelope plane retain their independent
  supporting-plane evidence and convex stock contacts.

- **Face accounting and record coverage (for #100).** Recognised convex corner
  treatments can supply replaced box corners; certified enclosed spline trims on
  native surfaces no longer veto stock evidence. New `plate_edge` and `stock_wall`
  reasons require plate perimeter/support and direct convex stock anchors, reject
  concave cut boundaries, and keep plate-only notches unexplained. Drill-point
  holes claim their terminal cones; rounded rectangular slots claim both proved
  end walls after reconciliation, preserving feature selection and the inventory
  floor. Schema remains recognition `/6`, fingerprints `/3`; affected feature
  fingerprints change faces, centroid and adjacency, with correspondence retained.
  CTC-01 has 90 feature, 20 body and 7 unexplained faces (formerly 86/0/31).
  The issue omitted four V-notch flanks and incorrectly assumed cap 104 was already
  claimed by `polygonal_bosses`; those stay unexplained. Four rectangular-notch
  side walls retain their existing step-level claims. No notch or boss cap is body.
- **Prove rectangular pocket boundaries before class scoring.** Publish `rectangular_boundary`
  only for an intact straight rectangular floor with four full-height inward planar walls,
  uniquely owned cavity evidence and no extra treatment faces. Circular-end pockets and blind
  corner steps exclude that proved closed rectangle; unclassified boundaries remain ambiguous.
  Against mapping round 2 alone on 2,000 dev models, rectangular-pocket instance recall/precision
  improve 0.1946/0.1539 to 0.8452/0.6678, circular-end 0.2782/0.1382 to 0.7910/0.6138, and
  blind-step 0.7850/0.3919 to 0.7850/0.6141. Their face recall/precision improve respectively
  0.4477/0.7492 to 0.7030/0.8216, 0.4358/0.4696 to 0.6392/0.7689, and
  0.7567/0.4762 to 0.7567/0.6869; no class loses true positives.
  Pocket fingerprints gain the invariant `rectangular_boundary` trait within format v3.

- **Complete pocket boundaries past intersecting mouths.** A uniquely owned intact rectangular
  floor can prove both observed end walls after a crossing cut opens the mouth wire. Existing
  cavity-emptiness and role proofs remain required. The 2,000-model dev set gains one more
  rectangular-pocket TP without extra predictions: instance recall/precision
  0.8438/0.1934 to 0.8452/0.1937 (594 to 595 TPs).

- **Recover rectangular pockets from intact floors.** A closed straight-edged floor with a
  concave wall on every edge now supports four-sided sections too, retaining all cavity,
  floor and opening volume proofs. The 2,000-model dev set gains one rectangular-pocket TP:
  instance recall/precision 0.8423/0.1932 to 0.8438/0.1934 (593 to 594 TPs).

- **Complete pocket wall evidence.** A uniquely owned cavity now retains its observed planar
  end walls or the sides smoothly joining both obround caps as defining faces; floors remain
  context and ambiguous ownership keeps the seed unchanged. On the 2,000-model MFInstSeg dev
  set, rectangular-pocket instance recall/precision rise from 0.1946/0.0446 to 0.8423/0.1932
  (137 to 593 TPs), and circular-end-pocket from 0.2782/0.0985 to 0.7910/0.2799
  (185 to 526 TPs), with unchanged prediction counts and no model/class TP losses.

- **Subdivided oblique-step boundaries.** Merge only collinear outer-edge vertices and
  complete straight seam intervals; retain gaps, bends and non-quadrilateral outlines
  as refusals. MFInstSeg dev slanted-step instance recall 302/683 → 318/683
  (0.4422 → 0.4656), face recall 604/1447 → 636/1447 (0.4174 → 0.4395);
  both precisions remain 1.0000.

- **Circular steps opening on shoulders.** Accept a local convex opening only with
  outward perpendicular terminals, incident orthogonal corner supports and an empty
  terminal sweep. Ambiguous axial ends remain refused. MFInstSeg dev circular-step
  instance recall 499/666 → 530/666 (0.7492 → 0.7958), face recall
  1000/1377 → 1062/1377 (0.7262 → 0.7712); both precisions remain 1.0000.

- **Angled-step blind-cap evidence.** Concave triangular caps perpendicular to the run
  define the cut; convex stock terminals remain context. MFInstSeg dev triangular-step
  instance recall 426/643 → 458/643 (0.6625 → 0.7123), precision 0.8894 → 0.9562;
  face recall 458/1345 → 915/1345 (0.3405 → 0.6803), precision 0.9562 → 0.9744.

- **Paired ramps in short stock.** Establish the valley axis from its seam and convex
  opening / concave blind terminal, independently of the stock aspect ratio. An alternate
  full-run concave sidewall path closes a pocket and remains refused. MFInstSeg dev
  two-sided-step instance recall 339/650 → 519/650 (0.5215 → 0.7985), face recall
  1020/2065 → 1560/2065 (0.4939 → 0.7554); both precisions remain 1.0000.

- **Drilled oblique-step walls.** Check the rectangular outer boundaries independently
  of inner drill loops, retaining convex joins and the exact empty-sweep proof. MFInstSeg
  dev slanted-step instance recall 271/683 → 302/683 (0.3968 → 0.4422),
  face recall 542/1447 → 604/1447 (0.3746 → 0.4174); both precisions remain 1.0000.

- **Shallow oblique through steps.** Require principal supports to have zero transverse
  normal components within angular precision, so shallow slanted walls retain their
  oblique role. MFInstSeg dev slanted-step instance recall 137/683 → 271/683
  (0.2006 → 0.3968), face recall 274/1447 → 542/1447 (0.1894 → 0.3746);
  instance and face precision remain 1.0000.
- **Lip-bevelled blind-slot scoring.** Existing `section_recesses` can prove a
  rectangular U sweep whose mouth has one flared planar bevel. Map only its complete
  straight five-vertex profile, one planar blind cap, one open run end, and a run
  strictly longer than both nominal section dimensions beyond publication uncertainty.
  On 2,000 dev models, rectangular_blind_slot instance recall/precision improve from
  0.4758/0.9833 to 0.4919/0.9839 (59 to 61 TP). Face recall/precision change from
  0.4618/0.9833 to 0.4736/0.9758 (236 to 242 TP): the existing defining bevel faces
  remain predictions, while cap context is not promoted. Both extra instance
  predictions are correct. No class loses TP; no engine rule or failure count changes.

- **Conservative geometric subtype scoring.** Compare published straight section
  coordinates at their declared precision against complete triangles, rectangles and
  regular hexagons; exclude only a proved alternative canonical profile. Retain treated,
  intersected or unresolved profiles under the old correspondence. Blind-hole scoring
  excludes proved through ends but retains unknown ends. Pocket scoring excludes proved
  incompatible corner-notch or half-cylindrical-end subtypes without treating an absent
  flag as proof of another type. On 2,000 dev models, every class/model retains all face
  and instance TP and recognition failures remain zero. Per-class recall/precision:

  | Class | Instance recall/precision, before → after | Face recall/precision, before → after |
  |---|---|---|
  | triangular_passage | 0.8028/0.3478 → 0.8028/0.8937 | 0.7938/0.2492 → 0.7938/0.8461 |
  | rectangular_passage | 0.6547/0.2878 → 0.6547/0.8953 | 0.6473/0.2740 → 0.6473/0.8720 |
  | 6sides_passage | 0.7682/0.3437 → 0.7682/0.9152 | 0.7526/0.4900 → 0.7526/0.9398 |
  | blind_hole | 0.9789/0.3450 → 0.9789/0.5074 | 0.5018/0.3510 → 0.5018/0.5129 |
  | triangular_pocket | 0.8903/0.4635 → 0.8903/0.9262 | 0.6627/0.3098 → 0.6627/0.8776 |
  | rectangular_pocket | 0.1946/0.0446 → 0.1946/0.1539 | 0.4477/0.1577 → 0.4477/0.7492 |
  | 6sides_pocket | 0.8484/0.4559 → 0.8484/0.9443 | 0.7312/0.6107 → 0.7312/0.9494 |
  | circular_end_pocket | 0.2782/0.0985 → 0.2782/0.1382 | 0.4358/0.3092 → 0.4358/0.4696 |
  | rectangular_blind_step | 0.7850/0.2778 → 0.7850/0.3919 | 0.7567/0.3305 → 0.7567/0.4762 |

  Through-hole correspondence remains coarse: one flat-bottom record still contains a
  through-labelled face. No engine rule changes and no label selects a prediction.

- **Internal-round scoring correspondence.** MFInstSeg `round` labels include internal
  fillets: all 158 existing concave blend defining faces on dev are round-labelled.
  Extend the published `blends.side` selector to convex or concave, retaining the
  existing proof and leaving #89's convex-only `fillets` rule unchanged. Relative to
  convex-blend scoring, round instance recall/precision improve from 0.6373/0.9543 to
  0.9017/0.9638 (376 to 532 TP), and face recall/precision from 0.5617/0.9975 to
  0.7858/0.9982 (396 to 554 TP). No class loses TP or gains recognition failures.

- **Convex blend scoring.** Map the round class to already-proved `blends` with
  published `side = convex`, deduplicating their defining-face sets against `fillets`.
  No fillet radius floor or material-side rule changes. On 2,000 dev models, round
  instance recall/precision improve from 0.2831/0.9176 to 0.6373/0.9543 (167 to 376 TP),
  and face recall/precision from 0.2567/0.9945 to 0.5617/0.9975 (181 to 396 TP).
  No class loses TP and no new recognition failures occur.

- **Complete chamfer scoring correspondence.** Map internal `oriented_chamfers` as
  well as `chamfers`, matching their existing merged recognition-schema-6 publication;
  identical defining-face sets remain deduplicated. On 2,000 dev models, chamfer
  instance recall/precision improve from 0.4033/0.6967 to 0.5223/0.7343 (271 to 351 TP),
  and face recall/precision from 0.3862/0.7943 to 0.4975/0.8326 (309 to 398 TP).
  Recognition, other class scores and failure counts are unchanged.

- **Validation worker limits.** Snapshot and MFInstSeg baseline tools honour exported
  Cargo/test worker limits, and the baseline scorer honours `MFI_WORKERS`; defaults and
  all regression refusals are unchanged. Recognition scores are unchanged.

- **Annular floor/rim partitions.** Smooth coplanar floor pieces and split circular
  edges retain one annular groove when their two closed boundary cycles cover full,
  concentric circles; overlapping arc length alone is not proof. All floor pieces
  define the feature, and strict solid/mouth evidence remains required. On 2,000 dev
  models, Oring instance recall/precision improve from 0.8624/1.0000 to 0.8640/1.0000
  (520 to 521 TP); face recall/precision improve from 0.8301/1.0000 to 0.8317/1.0000
  (1,563 to 1,566 TP). No other class loses TP or gains failures.

- **Semicircular-bottom blind slots.** Publish `semicircular_blind_slots` for a complete
  half-cylinder tangent to two rectangular sides, with one planar blind cap and proved
  open run/lateral mouths on a strictly valid solid. Map MFInstSeg
  `v_circular_end_blind_slot` to this geometry instead of the quarter-cylinder/flat-floor
  family used for its horizontal counterpart. On 2,000 dev models, instance
  recall/precision rise from 0/0 to 0.7971/0.9821 (110/138 TP); face recall/precision
  rise from 0/0 to 0.7885/0.9821 (440/558 TP). No other class loses TP or gains failures.

- **V-section through channels.** Publish `v_channels` for two complete rectangular
  planar walls meeting concavely, with coplanar open lips and two open run ends, on a
  strictly valid solid. Wall pairs contained in a proved closed passage belong to that
  passage, rather than a separate channel; passage records are unchanged. Map
  MFInstSeg `triangular_through_slot` to this family. On 2,000 dev models, instance
  recall/precision rise from 0/0 to 0.3836/0.9180 (56/146 TP); face recall/precision
  rise from 0/0 to 0.3463/0.9508 (116/335 TP). No other class loses TP or gains failures.

- **Circular through-channel scoring.** MFInstSeg mapping schema 2 permits selectors over
  published record fields, with geometric evidence for each selector. Map
  `circular_through_slot` to existing `section_recesses` classified as `channel` and
  `circular`; recognition is unchanged. On 2,000 dev models, instance recall/precision
  rise from 0/0 to 0.5488/0.9474 (90/164 TP); face recall/precision rise from 0/0 to
  0.4577/0.9583 (92/201 TP). No other class loses TP and there are no new failures.

- **Annular face grooves.** Recognise a planar annular floor between complete coaxial
  cylindrical walls terminating at one open plane, with strict valid-solid evidence.
  Publish `annular_grooves` in recognition schema 6 and map MFInstSeg Oring to its floor and two
  defining cylindrical walls. On the 2,000-model dev set, Oring instance recall/precision rise from
  0/0 to 0.8624/1.0000 (520/603 TP); face recall/precision rise from 0/0 to
  0.8301/1.0000 (1,563/1,883 TP). Other classes and recognition failures are unchanged.

## 0.2.0-alpha.2 (2026-10-24)

Upgrading from 0.2.0-alpha.1:

- **`oriented_slots`, `oriented_chamfers` and `oriented_slot_patterns` are gone** from the
  published document: their records are in `slots`, `chamfers` and `slot_patterns`, whatever
  the recognition frame. Feature IDs of formerly oriented records change; the schema stays
  `quiddity-rust/recognition/6` and fingerprints `/3`. See [docs/recognition-6.md](docs/recognition-6.md).
- **API.** The typed `Deref` view of `PublishedFeatures` is removed: use `families()` or
  serialisation.

- **Slot precision in turned frames (for #92).** Converted slots retain measured
  extents instead of rounding distances to 0.01 mm. Slot patterns use raw member
  centres for pitches and directions, with coordinate-floor axis snapping and
  face-stable array sense. File-axis slot extents keep their existing values.

- **One published family per feature kind (for #92).** Recognition schema 6 merges
  oriented slots, chamfers and slot patterns into their plain families, preserving
  proofs and counts. Plain records precede oriented records; IDs, pattern members,
  evidence and accounting follow the merge. Fingerprints stay version 3, but merged
  records' fingerprint values change within v3: family/ID, oriented chamfer `turned`,
  and oriented slot source-end proof traits. As with plates in #71, the version is
  unchanged. Correspondence accepts 0.1.1's oriented records and retains their old IDs
  in the pairs. See [recognition-6.md](docs/recognition-6.md) for field mapping and
  moving saved references by defining faces or correspondence. File-axis letters
  and the crate version remain unchanged.

## 0.2.0-alpha.1 (2026-10-24)

Upgrading from 0.1.1:

- **Recognition schema 6 (#92).** Published records have no `local` fields. An axis field
  (`axis`, `long_axis`, `width_axis`, `other_axis`, ...) is a file-axis letter as before, or a
  unit vector in file coordinates; a converted record carries an `origin` and its measuring
  axes. Only records that had `local` fields change; the top-level `frame` is provenance only.
  Readers must accept `quiddity-rust/recognition/6`: see [docs/recognition-6.md](docs/recognition-6.md).
  Fingerprints stay `quiddity-rust/fingerprint/3`.
- **API.** `Recognition.features` and `Mapped` use `PublishedFeatures`; `Mapped::local`,
  `fingerprinted_local` and `LocalFields` are removed. Plate `lo`/`hi` are `Placed<f64>` (#84).
- **Changed results.** Frames change on parts whose file axes win the new vote (#81): CTC-02
  and FTC-07 AP242 become axis-aligned, cgb217 and cgb241 change frame. Concave rounds are no
  longer convex fillets (#89). CTC-02's 49.5 mm rows are no longer a pattern (#82).
  Re-recognise rather than reuse 0.1.1 output.

- **Publish nonprincipal measurements in file coordinates (for #92).** Recognition schema 6
  removes `local`. Formerly frame-relative directions use unit vectors; relative coordinates
  have explicit origins and measuring axes. Ordinary file-axis records and intrinsic
  fingerprints retain their values. Recognition frame voting and oriented families are unchanged.

- **Decide fillet convexity from the face (for #89).** Both prismatic paths now require
  an outward-facing cylinder. cgb241 face 27 returns to its concave R20 blend: fillets
  fall from 2 to 1, with convex face 47 retained. cgb202 loses 17 inward-facing false
  fillets (296 to 279) and recovers 3 concave blends (59 to 62); CTC-03 loses 6
  inward-facing false fillets (17 to 11) and recovers 5 blends (10 to 15).
  CTC-02 rc/AP242 keep 21/20 fillets; FTC-07 rd/AP242 keep 16/16. The raw inventory
  also drops 13 concave candidates on 12 MFCAD++ parts, 21 on 13 holdout parts,
  21 on 18 captured fixtures, and 1 on golden_circular_blind_step. Every removal
  has per-face material-side evidence; no outward-facing fillet is removed.

- **Preserve tiny material rotations during recognition (for #81).** File-axis support
  preference keeps the original near-axis material representative; publication alone snaps
  within the coordinate floor. sm-hanger again retains its 2.42e-9-radian inferred tilt while
  publishing in file axes, and a 1e-6-radian copy retains all 6 blind pockets and its pattern.

- **Frame inference votes over complete direction sets (for #81).** Planar normals and
  cylinder axes each vote once per distinct coplanar plane or coaxial equal-radius cylinder; file axes win a tie, while genuinely rotated parts retain
  their intrinsic frame. Real 1° features no longer merge into the first direction read.
  CTC-02 AP242 fillets rise from 3 to 20 (rc has 21: its extra R1.093 feature is absent
  from AP242); FTC-07 AP242 fillets rise from 13 to 16 and polygonal bosses from 0 to 4,
  with all 5 plates retained. cgb202 fillets rise from 272 to 296 and cgb217 from 6 to 14;
  cgb207 recovers its missing file-axis fillet at a total of 20. All 43 Specify fillet
  regressions are recovered. Parallel chamfer support edge directions are compared without endpoint-order dependence
  after frame normalisation, recovering mfcadpp/10252's missing 18.694-mm, 0.54×45°
  chamfer (0 to 1), the 44th Specify regression. CTC-02 AP242 also gains 4 pockets (0 to 4)
  and step levels (2 to 13); its 4 former risers were outer envelope walls seen in the wrong
  frame, and are gone. FTC-07 AP242 step levels rise from 6 to 8. Mixed-direction parts can
  change frame and so directional families: cgb217 moves from 13.1° to 45° (98 against 96
  supports) and cgb241 from the file axes to 27.4° (20 against 18). On cgb241 that relabels
  two blends (faces 27 and 47) as fillets; face 27, a concave R20, is a blend again after
  #89, leaving only face 47 relabelled. Counting distinct surfaces rather than faces keeps
  mfcadpp_regressions/11512 aligned and unchanged despite split channel faces (15
  file-axis surfaces against 10 rotated). Measured analytic evidence accompanies every bounded framed-floor allowance; broader
  shallow-support fillet coverage remains a limitation.
- Plate endpoints are published once on the file's 0.001 mm grid, with exact face
  separation retained for fingerprints (for #84). Their `lo`/`hi` fields now use
  `Placed<f64>`, as other rounded positions do, retaining the original planes through
  subsequent motions. Nearby projecting details no longer
  extend a predominant plate skin within the opposing skin's transverse envelope:
  whistle_frame_reference is 7.0 mm thick again (for #85). The six supporting-plane
  corrections from #71 remain in place; only whistle's plate fingerprint thickness changes.
- **CTC-02's 49.5 mm rows are not published as a pattern (for #82).** Its six ø8.38
  holes at x = ±25, ±74, ±122 are spaced 48, 49, 50, 49, 48. Alpha.8 chose one of two
  mirror-image three-hole rows (spacings 49 and 50, mean 49.5) by input order; both share
  the two central holes and have equal support, so under ADR 0011 neither is published.
  No refusal record is emitted; every hole is still recognised, and the 13 other patterns
  remain. A regression test pins the part and its hole stations.
- **Identical countersinks at opposite bore mouths stay attached (for #83).** The ø6 hole
  in draftwright-rust's two-face fixture again links to its ø14, 90°, 4 mm deep seat;
  both countersink records remain (2). A through hole retains its symmetric seats and
  both sets of supporting faces. Its `csink` refers to the seat at the presentation end;
  competing seats at one mouth still refuse.

## 0.1.1 (2026-10-22)

Upgrading from 0.1.0:

- **Record position fields are `features::placed::Placed<T>` (#69).** A field that holds a
  rounded position (a hole's `location`, a fillet's `at`, a blend's `center`, and so on) is now
  `Placed<T>`. It dereferences, compares and serialises as the published value, so reading it
  and recognition documents are unchanged; code that builds records or destructures such a
  field takes the value with `*` and builds one with `Placed::exact` or `.into()`.
- **Changed results.** Six plates' `lo`/`hi` and fingerprint `thickness` change (#71; the
  fingerprint version stays `quiddity-rust/fingerprint/3`); CTC-04 loses its 12 false
  countersinks (#76); framed positions move by less than one grid step (#69); sm-hanger's
  records are published in file axes (#70). Re-recognise rather than reuse 0.1.0 output for
  these parts.

- **Chamfer corners are no longer countersinks (for #76).** A countersink's cone must now run
  at least 270° round its axis (all faces on that cone together). On NIST CTC-04 the 12 reported
  countersinks were the quarter-cone corner faces of the 5×45° pocket-rim chamfer, seated only on
  the pockets' R5 corner-radius walls; they are gone, and the corner faces are now `unexplained`
  in the face accounting (no record spans the rim round its corners). No other corpus part
  changes; whole cones over a bore are kept.
- **A join within one surface on the outline is judged as the silhouette it is (for #75).**
  Hidden-line projection judged a seam or same-surface join lying on the view's outline from
  the edge's curve, which a file may leave a hair inside the surface: NIST CTC-05's shaft
  outline (edge 375, 1.5e-8 inside its cylinder) sent the ray along the surface into the
  cylinder's other half, and the front view drew it hidden. Such an outline edge is now judged
  from 1e-5 of the part's size outside its first drawn face, as traced silhouettes are. Across
  the corpus only outline stretches change, in 11 parts: of 594 mm now drawn visible, 392 mm
  already lay under a visible line, 190.5 mm is CTC-05's shaft, 8.9 mm is in cgb203's side view
  (closer to OpenCascade) and under 1 mm is in each of six other parts.
- **CTC-05 is in the OpenCascade hidden-line comparison (for #75).** `tools/capture_hlr.py`
  keeps CTC-05 although its record exceeds the size limit; its four views agree with
  OpenCascade. Its edge 226 ends on a vertex 0.018 mm off its circle's plane, so the edge's
  exact circle strays up to that far from the stretch's points; the comparison allows that gap
  for CTC-05 only (`references/drawings.json`), and the circle is still drawn exactly.
- **A compound's child order does not change recognition; a test now pins it (for #73).** The
  1 channel against 2 in #73 is the file: draftwright-rust's forward-order `two-channels.step`
  holds one occurrence of the block, the reversed file both.
- **Faster STEP reading (for #72).** The inverted-shell repair (#59) no longer integrates
  every face of every solid on each read. It first looks for one face with an outward witness,
  by ray parity against boxes that certainly hold each face (no face interior sampled), which
  proves the shell is not inverted. The full test (sampled boxes, signed volume, every face
  inward, wire senses) runs only when that proof is not found. The same shells are repaired,
  with the same reports, part definitions and masses. Instructions retired, v0.1.0 → now
  (alpha.8 for reference), for `read_step` and `read_part_definitions`: nist_ctc_02 10.3G →
  0.9G (0.88G); nist_ctc_01 0.55G → 0.21G (0.20G); gramel string_post 0.90G → 0.27G (0.13G).
  string_post is still about twice alpha.8: the remaining cost is in the proof's rays, which
  build the B-spline surfaces' grids and edge deviations that recognition needs anyway, so a
  read that never recognises (such as a PMI-only read) still pays it.
  `read_part_definitions` still builds the B-rep and runs the repair: the PMI edge numbering
  depends on the repaired face senses, so skipping it would renumber edges on inverted inputs.
- **A plate's `lo` and `hi` are again faces of the part (for #71).** Since #50 a side whose faces
  lie on several nearby planes published the midpoint of their face band, a plane no face lies
  on (GRM-03's thumbwheel screw: thickness 2.25 between faces 2.5 apart). The midpoint still
  chooses the band; `lo` is now the lowest of the −axis side's planes and `hi` the highest of the
  +axis side's, unrounded, which exchange correctly when the part is reversed. Six of the
  corpus's 48 plates change, with their fingerprint `thickness`; the fingerprint version stays
  `quiddity-rust/fingerprint/3`, whose meaning (thickness is `hi − lo`) is unchanged.
- **Framed records are on their published grids (for #69).** A position a recogniser rounds
  (a fillet's `at` to 0.001 mm, a hole's location to 11 significant figures, a recess's
  `w_center` to 0.01 mm, a body key's box to 1e-6 mm) now keeps the value it was rounded
  from. Framed recognition carries that unrounded value through the frame's motion and rounds
  it once, in the file's coordinates, on the same grid; a decimal half-way point within the
  coordinate floor takes the even neighbour. Positions derived from published ones (pattern
  centres, a gusset mirror plane, an oriented slot's centre) are derived again from the
  published values. Values move by less than one grid step: NIST CTC 01's hole at
  `-124.99999999647548` is `-125.0`. Section recesses publish their frame origin on the
  plane through the file's origin across the run, with run coordinates measured from it.
  Sizes, counts, orders and fingerprints are unchanged (fingerprints read the values as found
  in the frame). Record fields that hold positions are `features::placed::Placed<T>`, which
  dereferences to the published value; build one with `Placed::exact` or `.into()`.
  Positions a recogniser publishes unrounded (a plate's faces, a boss's location, step and
  riser levels, sheet-metal and thin-wall bodies, freeform poles, a hole pattern's centre as
  the mean of its members) are carried unrounded, as before. Each end of an interval is
  rounded in the file on its own, so `hi - lo` can differ from the published size by one grid
  step where it did not before (and agree where it did not): read sizes from the size
  fields, not from interval ends.
- **No noise near zero in significant-figure positions (for #69).** A hole's `location` (11
  significant figures) and a circular blind step's points (6) kept round-off near zero, such
  as NIST CTC 01's holes at z = 4.3e-11. A coordinate within the kernel's coordinate floor
  (`COORD_FLOOR`, 1e-6 mm) of zero now publishes as 0. Other values keep their significant
  figures: hole patterns are found from the published locations, and rounding those to
  0.001 mm loses patterns.
- **Near-aligned frames are published in the file's axes (for #70).** Recognition still runs
  in the frame as inferred. Its records are published through the signed permutation of the
  file's axes nearest the frame when that moves no point of the part by more than the
  kernel's coordinate floor (`COORD_FLOOR`, 1e-6 mm; the rotation's distance from the
  permutation times the part's reach from the frame origin), so they map to the file's axes
  exactly instead of staying frame-local, and differ from the exact motion's by less than
  the floor. On `sm-hanger.step` (2.4e-9 rad off) the six fillets, the plate and the body
  keys are now in the file's axes; only step levels, read along the frame's z by
  specification, stay local. Recognition and fingerprints are unchanged: fingerprints read
  the records carried through the exact motion.

## 0.1.0 (2026-10-22)

Upgrading from alpha.9:

- **Recognition API (#61).** `correspondence::recognise(&Part)` is the one entry point and
  returns framed records: on a part that is not axis-aligned in its file, read `local`
  fields through `frame`. `recognise_placed` is gone, and caller-space
  algorithms are private: `features::recognise`, `recognise_<family>`, discovery and
  helper functions, `features::context::Context`, `recess_reduce::merge_proposals`, the
  reader-based `frames` helpers (`prepare_framed*`, `working_part`, `FramedPart`,
  `FramedRecognition`, `FramedError`) and `evidence_view::build_recognition_evidence`.
  Feature record types stay public. `RecordFrame::CallerSpace` exists only in crate tests,
  so drop it from exhaustive matches. The `python-parity` feature is removed (#67). `read_step_placed` and `read_step_file_placed` refuse
  non-orthonormal and non-finite placements.
- **Recognition documents are `quiddity-rust/recognition/5` (#66)** with a `face_accounting`
  array: every face is feature, refused, body or unexplained. Versions 3 and 4 still read,
  with accounting `None`. `Recognition` gains `input_repairs` and a private field, so it
  can no longer be built as a literal. `RecognitionDocument` gains `face_accounting` and
  `input_repairs` (#59, #66).
- **Records may differ from alpha.9's (#57, #58).** Placement- and order-dependent choices
  were corrected, and a few readings are now refused (ADR 0011).
  Fingerprints stay `quiddity-rust/fingerprint/3`, but re-recognise rather than reuse
  stored IDs, faces or dimensions.
- **haecceity uses step-io 0.3 (#62).** Part 21 strings are decoded text, spans are `u64`,
  and schema names are `schema.raw`.
- **PMI (#60).** Reader binding `/11`. `Zone` has a new `affected_plane_kind` field, and
  `WriteReport` is `#[non_exhaustive]`, and `PartProvenance` gains `note_callouts`. JSON
  documents stay version 2.
- **License.** Both crates are Apache-2.0 (#55).

New in 0.1.0: the B-rep STEP writer and `quiddity brep [--pmi]` (#64, #65), PARABOLA geometry
(#62), the inverted-shell repair (#59), revolution volumes (#56), and a regression record that
Rust owns, with Python no longer consulted (#67).

### Added

- Complete recognition face accounting: feature record IDs, named refusals and reasons,
  positively established body faces (`stock_box_side`, `stock_box_notched`,
  `stock_box_split`), or unexplained. The conservative
  geometry rules and independent MFInstSeg ratchet are in [docs/face-accounting.md](docs/face-accounting.md).
  No feature record or fingerprint changes.
  **Upgrading:** all newly emitted recognition documents, including `quiddity serve`, use
  `quiddity-rust/recognition/5` and include a `face_accounting` array indexed by file face.
  Read the group on each face; do not interpret missing accounting on older documents as
  an empty unexplained list. Versions 3/4 still deserialize with accounting `None`.
- A B-rep STEP writer, `haecceity::brep_write::write_step`: a loaded `Part` (every solid,
  voids included, and faces in no solid; every surface and curve kind the reader holds,
  NURBS, parabolas, hyperbolas and swept surfaces included; pcurves; orientation; placed
  instances in components placed as the file placed them) written as a new AP242 file through
  step-io 0.3's `StepBuilder`, deterministic, with its semantic PMI carried through
  `pmi::write` and every item not carried named in the report. Reading the written file gives
  the same part bit for bit and the same recognition; geometry that did not resolve is refused
  by name; source product names are kept. `quiddity brep <file.step> -o <out.step>` writes a
  file's part with its PMI, or with `--pmi <pmi.json>` with the PMI of a `quiddity-pmi`
  document bound to that file (edit PMI as JSON, write it with the B-rep to a new file);
  `tools/check_brep_write_occt.py` checks written files against OpenCascade. Design, guarantee
  and refusals: [docs/brep-writer.md](docs/brep-writer.md). For files we were given, PMI edits
  stay byte-preserving (`pmi write`).
- `pmi::without`: a part's PMI less some items and everything that refers to them (moved from
  the PMI round-trip test). `Part::file_uncertainty`: the source file's length uncertainty.

- Read parabola edges and faces bounded by them. Like hyperbolas, finite parabola spans
  use exact quadratic B-splines for evaluation, sampling, bounds and mass/area integration;
  rigid transforms retain their native conic geometry. OCCT trim points take precedence
  over conflicting parabola parameters; parameter-only trims use ISO 10303-42's
  dimensionless parameter `(F*u*u, 2*F*u)` because no point establishes a writer's convention.

- AP242 PMI writing of composite, precedence and simultaneity tolerance relations; stated
  default-tolerance table cells and decimal places within them; material density in its own
  dimensionally correct derived unit; edition 4 relationship targets and affected-plane links.
- Legacy manufacturing-requirement notes migrate to semantic text or unambiguous surface
  texture. `standard_form` exposes the expected requirements and the CLI write report adds
  `note_migrations`. Replace removes legacy properties and their owned presentation. The reader
  binding holds affected planes and table qualifiers and separates relation targets from
  feature composition; JSON document version 2 stays compatible.
- Regression fixtures for the new forms, five ordered numbered part notes across replace and
  resumed add, and Python specify-note migration. Literal target and standalone-decimal
  schema/practice conflicts use the reported exemptions authorized on 2026-10-20 (evidence
  in `step-ap242.md`).

- Write every model datum-target shape and the datums it establishes (PMI practice §6.6),
  and decimal-only Figure 3 tolerance cells/defaults. `practice_schema_conflicts` reports the
  exact added instance/rule exemptions authorized by the maintainer (target WR5 only, decimal
  cell WR3/WR4). Structural validation and every other rule remain mandatory; raw rules and
  NIST file-wrong pins are unchanged. Reader binding `/11` projects anonymous decimal-only
  carriers to part defaults and keeps semantic text on targets separate from parameters.
- Synthetic target/precision fixtures, the 13 CTC-02/FTC-10 target clean-copy round trips,
  and OCCT cross-checks including shared target supports; no target-refusal stripping.

### Changed

- Rust owns its regression baseline, with source-commit provenance and deterministic gzip
  expectations. Regenerate with `python3 tools/rust_snapshot.py`, review decompressed changes
  with `--diff BASE_REF`, and verify current HEAD with `--check`. Python is no longer consulted.
- Removed Python recognition/PMI oracle outputs, capture-only tools, parity harnesses and the
  `python-parity` Cargo feature. Caller-space algorithms are private; their internal tests
  retain independent reference checks. The MFInstSeg scorer compiles the shared private engine
  without a feature flag, preserving its scoring semantics and label floors. Python-written inputs, live OCCT checks, NIST/design-intent,
  analytic, label, motion and inventory-floor tests stay. Independent ledgers live under
  `tests/fixtures/references/`; retired verdicts are archived with evidence and commits in
  `docs/history/python-parity.md`.

- Haecceity now uses step-io 0.3, including its read-only model API, streaming readers,
  typed conics and shell/face/bound/edge-use `Orientation`. Haecceity's B-rep orientation
  flags and public geometry API remain unchanged. Hyperbola spans retain the existing
  arithmetic, using step-io's typed geometry as their source.
  **Public Part 21 API:** `p21::Attribute::String` and `Document::graph()` now contain
  decoded Unicode text. Pass plain text to `Attribute::String`; `p21::encode` escapes
  it on output. `p21::escape`/`decode` still convert encoded string bodies, and must
  not be applied to already decoded attributes. Re-exported parser spans use `u64`
  byte offsets, as in step-io 0.3. The raw graph's schema names are now the
  `schema.raw: Vec<String>` field (formerly `schema.raw()`), and its upstream
  `Graph` type is non-exhaustive, so callers cannot construct it with a struct literal.

- One supported recognition entry point: `correspondence::recognise(&Part)` recognises in the
  inferred part frame using an in-memory rigid transform, without a reader closure or second
  STEP read. Haecceity's `Part::transformed` preserves topology and source indices and rebuilds
  derived caches lazily; non-rigid placements and reflections are refused.
  **Upgrading:** `recognise` now returns framed records. Some fields are `local` on parts not
  axis-aligned in their file; consumers must read them through `frame`. `recognise_placed` is
  gone. Caller-space `features::recognise` and `recognise_<family>` are no longer public in
  builds. Discovery, inventories, context construction and caller-space helpers are private;
  feature record types remain public. Internal unit tests exercise these algorithms without
  a feature flag. The old reader-based frame helpers and `RecordFrame::CallerSpace` exist
  only in crate tests.
  `Part::transformed` is new public haecceity API. Both `read_step_placed` and
  `read_step_file_placed` now also reject non-orthonormal and non-finite placements, in
  addition to reflections.

- Chamfers, fillets and circular blind steps recognise perpendicular supporting planes rolled
  about a principal run axis, using the planes’ geometry. Motion tests and tighter breakdown
  limits cover the recovered features; the default recognition route is unchanged.
- Recognition no longer depends on a part's placement or on input order where ADR 0011 says it
  must not: every first-wins, sign or ordering selector was audited and corrected (holes and
  counterbore stacks, bosses, recesses and channels, plane corners, patterns, turned axes,
  circular patterns, thin walls, voids, coordinate clusters, frames, oriented chamfers). A
  remaining arbitrary choice is a presentation gauge, never a semantic one; only two readings
  that would publish different features are refused. Identical counterbores at both ends of a
  hole keep their dimensions and claim both mouths. A per-file, per-family inventory floor over
  1,453 parts guards against losing features; the few changed counts each carry OpenCascade or
  analytic evidence.
- **Recess proposal merging (`recess_reduce::merge_proposals`, now private) refuses
  equal-width role ties with different run axes when no body extents are available.**
  Previously input order selected an interpretation. Part-aware recognition uses intrinsic
  body extents to accept a unique reading; symmetric competing claims remain refused
  (ADR 0011). The document schema is unchanged.
- quiddity-rust and haecceity are relicensed from AGPL-3.0-only to Apache-2.0 by the copyright
  owner, matching Python quiddity. `LICENSE`, `NOTICE`, the CLA and CONTRIBUTING say so.
- Both crates are ready for crates.io: descriptions, repository, keywords and categories, an
  `include` list (sources, README, CHANGELOG, LICENSE, NOTICE; no test fixtures), and an exact
  version on quiddity's `haecceity` dependency. `cargo package --workspace` packages and
  verifies both (haecceity 520 KiB, quiddity 505 KiB compressed).

### Fixed

- Repair consistently inward closed solid boundaries on STEP import, reporting each
  affected solid in input repairs and recognition warnings. Mixed or unproved
  orientations remain unchanged (#53).
- Restore regression coverage for original-input note indices in refusals, reporting
  semantic-text and surface-texture requirements on unwritable features by their own items.
  Narrow datum-target exemptions to WR5; WR4 remains mandatory because every emitted
  target name is empty.

- Isolate relationship tolerance endpoints so OCCT composition traversal leaves other
  tolerances on their original faces. Correct the earlier projection-origin diagnosis.
- Distinguish affected intersection line/plane and orientation plane descriptions (§6.9.2.1)
  with optional `Zone.affected_plane_kind`; ambiguous variants are refused. The JSON
  addition is optional. Rust literals of `Zone` require the new field.
- Keep unitless legacy roughness as semantic text rather than invent micrometres. Report
  every supplied note callout and link removed callout ids/types to their original note in
  `note_presentation_removed`. `WriteReport` is now `#[non_exhaustive]`.
- Check and name tolerance relationship cycles as `geometric_tolerance_relationship.WR3`.
  Clarify that omitting a target description passes rules but loses its shape. OCCT
  affected-plane verdicts are not-applicable.

- Preserve a single sheet when converting radial `SURFACE_OF_REVOLUTION` line
  profiles, and recover boundary inversion stalled at a collapsed surface side.
  This corrects revolution face fluxes and mass properties without discarding
  their prescribed orientation (#53).

## 0.1.0-alpha.9 (2026-10-20)

Upgrading: fingerprints are now `quiddity-rust/fingerprint/3` and `correspond` refuses
version 2, so stored alpha.8 fingerprints must be regenerated from the STEP file (#51).
Feature IDs keep their `family/n` form and most are unchanged, but IDs are positional and
some records are added, removed, reordered or claim different faces (see Changed), and many
published sizes move. Re-recognise rather than reuse stored alpha.8 IDs, faces or dimensions.

### Added

- Add recognition document trust metadata: exact input-file SHA256, completed inventory
  mode, and strict per-record evidence status. Patterns inherit member proof; source
  refusals remain unproved. The fields are additive: documents keep their 3/4 schema tags and
  existing records, but a `/3` document is no longer byte-identical to alpha.8's; readers must
  ignore unknown fields. See [the trust contract](docs/recognition-trust.md) (#28–#30).
- `InteriorVoidRefusal` records: a bounded-air candidate whose sampled widening behind a throat
  is not established, previously dropped silently, is kept in the document's `interior_voids`
  family after the recognised voids, with `reason: "widening_behind_throat_unproved"` and its
  complete measurements. Its `faces` are the candidate's skin; it is `unproved`, claims no
  recognised feature, has no fingerprint and does not appear in the top-level
  `interior_voids` array. A document containing one is tagged `quiddity-rust/recognition/4`.
  `recognition::RECORD_TYPES` lists it under `interior_voids`. `Record::is_refusal()` covers
  it, so CLI and `serve` warnings do not list it as an unproved record
  ([docs/recognition-4.md](docs/recognition-4.md),
  [docs/recognition-trust.md](docs/recognition-trust.md), #49).
- New API: `recognition::{EvidenceStatus, RunMode}`, `Record::is_refusal`,
  `RecognitionDocument::{source_sha256, run_mode}`, `Record::evidence_status`,
  `Recognition::source_sha256`, `Features::{run_mode, evidence_status,
  interior_void_refusals}`, `features::interior_voids::InteriorVoidRefusal`,
  `features::evidence::strict_status`, `features::policy::round_measurement`; in haecceity, `step::decode_step_file_bytes` and
  `FaceMoments::second_moments` (central second moments). Code constructing these structs
  literally must supply the new fields (#28, #29, #33, #46, #49).
- Rust-first independent-reference policy (README, CONTRIBUTING): the Python captures are a
  frozen regression record; new behaviour is judged against OpenCascade, analytic fixtures,
  MFInstSeg/MFCAD++ labels and motion invariance (#22).
- Labelled-dataset accuracy: `examples/mfinstseg_score.rs` scores face and instance
  precision/recall against MFInstSeg (or MFCAD++ with `--mfcadpp`) through the source-cited
  [class mapping](tests/fixtures/mfinstseg_mapping.json); `examples/face_order.rs` and
  `tools/check_dataset_face_order.py` verify face order against OpenCascade; `tests/mfinstseg.rs`
  ratchets a hash-pinned 200-model sample (runs only with `QUIDDITY_MFINSTSEG` set; dataset not
  committed), updated with `tools/update_mfinstseg_baseline.py` (#23–#25).
- Evidence tools: `tools/check_face_integrals.py` with `examples/face_integrals.rs` (live
  OpenCascade face integrals and an independent 3D-boundary integration), and
  `tools/centroid_evidence.py`, `tools/perimeter_evidence.py`, `tools/drawing_evidence.py` with
  `examples/centroid.rs` and `examples/trim_lengths.rs` (boundary-flux centroids, raw STEP trim
  lengths, 3D silhouettes) (#35, #41, #43).

### Changed

- Fingerprint version 3 (#51): sizes are measured from raw geometry before positions are
  rounded, with decimal half-way points within the coordinate floor rounded ties-to-even
  (e.g. 92.075 → 92.08; #46); equal pocket wall separations keep all walls and choose by face
  identity, so square-footprint pockets now claim all four walls (#45); a hole stack with equally
  wide distinct ends opens at the end its cylinder's own axis points to, not the end high in
  world space (#47); groove supports are found symmetrically at both floor ends, and a proved helical thread root (cgb243 face 224) is no
  longer also published as a groove (#48); void sampling uses a box-centred lattice, which
  changes sample counts and volume estimates (#49); plate face bands use the midpoint of their
  extreme planes at full precision, which changes `lo`, `hi` and thickness (#50). Coordinate
  clustering and level-riser tests now include the tolerance boundary (#45). See
  [docs/correspondence.md](docs/correspondence.md).
- Records that change on existing parts include: mfcadpp_regressions/11512's chamber on faces
  33–34 becomes an `InteriorVoidRefusal`; a GRM-03 riser on the level-tolerance boundary is
  no longer published; nist_ctc_03's two slots change order (#45, #46, #49).
- Under motion, the invariance ledger's `rust-wrong` entries fall from 22 to 0 and the
  correspondence ledger's from 53 to 2; both remaining are mfcadpp/10170's section-recess
  `run_interval` endpoints on the three-decimal grid (#45–#50).
- Face integration controls error on every component (area, first and second moments) in
  dimensionless coordinates. Stored areas, centroids and framed coordinates move by at most
  3e-8 relative on the 30 quality parts; nist_ctc_05's framed pocket length on the 60.325 tie
  moves between 60.32 and 60.33 (#33).
- haecceity `face_mass` and `face_moments` return `None` for a non-finite or non-positive
  integral instead of a zero or `abs()` value (#33).
- Parity ledgers: undetermined verdicts fall from 113 to 2 (#36, #42, #44), settled with
  OpenCascade, independent boundary integration, MFCAD++ labels and motion evidence; the two
  left are cgb242 face 483's area and moments. Settling them changes only verdicts and reasons.
- CLI and `serve` warnings now read `<path>: warning: <reasons>; retained N records; unproved
  records [ids]`. The reasons are unresolved geometry, no solid (shell geometry only), solids
  failing strict validity, a local-degradation retry, or unproved record evidence. Refusal
  records are excluded from the unproved list. A refused section-recess projection keeps its
  own `section-recess projection refused: <reason>` warning (#29).
- The frozen per-platform section-recess publication hashes are replaced by an in-run check
  that publication is additive to the same recognition without it (#33).

### Fixed

- cgb242's solid centroid is no longer refused after translation (#33).
- Correspondence anchors skip a face without an area instead of weighting it as zero (#34).

## 0.1.0-alpha.8 (2026-10-20)

### Added

- Recognise modelled (helical) screw threads (#20). A `modelled_threads` record carries its axis, side (internal or external), major and minor diameter, pitch, hand,
  number of starts and extent along the axis, and claims its flank, crest, root and runout faces
  with stated tolerances. Inconsistent geometry (e.g. varying pitch, unequal starts, missing
  opposed flanks) becomes a `modelled_thread_refusals` record with a machine-readable `reason`,
  claiming no faces; no ISO designation is inferred. Across the 100-part corpus five threads are found, on cgb243 (four)
  and threaded_connector_109 (one); unrecognised freeform faces fall from 74 to 66 and from 140
  to 4 on those parts, and the other 98 outputs are byte-identical. A diamond knurl and a
  round-wire spring are not recognised as threads; a shallow helical groove and a varying-pitch
  sweep are explicitly refused. See [docs/modelled-threads.md](docs/modelled-threads.md).
- New API: `analyse_modelled_threads`, `recognise_modelled_threads`, `ModelledThread`,
  `ModelledThreadRefusal`, `ThreadAnalysis`, `ThreadAxis`, `ThreadTolerances`; `Features` gains
  `modelled_threads` and `modelled_thread_refusals`; `evidence_view::PHYSICAL_FAMILIES` grows
  to 41 entries (#20).
- Recognition documents are `quiddity-rust/recognition/4` only when they contain thread records
  or refusals; all others stay `/3` byte for byte. `recognition::SCHEMA_VERSION` names `/4`;
  compare with `LEGACY_SCHEMA_VERSION` or `schema_version(&features)` (#20).

### Changed

- `haecceity::pmi::Accounting::presentation` counts graphic PMI only: annotation occurrences,
  draughting callouts, and the draughting models and presentation views that carry them.
  Geometry styling, colours, curve fonts, layers and shared representation contexts no longer
  count, so a geometry-only file reports no PMI presentation (e.g. NIST CTC-01 392 → 0; the
  CTC-01 AP242 file 843 → 71). The reader binding moves to `haecceity-pmi-read/8`; the JSON form
  stays version 2, and PMI JSON bound to `haecceity-pmi-read/7` is refused by `pmi check` and
  `pmi write`; re-run `quiddity pmi read` (#21).

## 0.1.0-alpha.7 (2026-10-18)

### Added

- Derive semantic PMI axes from coaxial revolution faces, median planes from two parallel
  planar faces, and a plane from a single planar face. Cross-check explicit constructive
  geometry: a point agrees with an axis when it lies on the axis or on a deriving surface.
  Retain deriving face indices and cylinder radius, and report unsupported or disagreeing
  geometry precisely. Dimension and tolerance targets can reference these records;
  qualifiers remain data.
- PMI document format 2 (`haecceity-pmi-read/7`): optional `derived.geometry` references
  the new `derived_geometry` list. See [the record format](docs/pmi-derived-geometry.md).
  The shared format version also moves the `quiddity parts` listing and write reports to 2.
  Existing version 1 documents must be regenerated from STEP.
- GRM-03 (a Gramel thumbwheel drive screw): all ten semantic dimensions now resolve to
  geometry (previously all refused), with nominals and qualifiers unchanged. NIST AP242
  output is unchanged; see [the integration evidence](docs/pmi-derived-evidence.md).

## 0.1.0-alpha.6 (2026-10-18)

### Changed

- Prism emptiness probes (used by native slot and recess recognition) now ask
  haecceity's bounded `fills_at_most(.., 0.0)` whether the prism holds any material,
  stopping at the first positive running volume, instead of computing the complete
  common volume (#16). Results are unchanged: unresolved-line semantics are kept, and a
  box that rounding collapses at extreme coordinates keeps the previous fraction-valued
  answer. In draftwright-rust#90, which combined this change with draftwright-side
  optimisations, planning NIST FTC-10's AP242 file fell from 203 s to about 5 s (most of
  the 203 s was spent in this probe), and the 65-part plan-time survey used 29% fewer
  instructions, with every plan JSON and SVG byte-identical.

## 0.1.0-alpha.5 (2026-10-17)

### Added

- Recognition document `quiddity-rust/recognition/3` retains Python-shaped
  `section_recesses` occurrences and source refusals, and now publishes
  `section_recess_patterns` (`SectionRecessArray`, `SectionRecessGrid`). Members are
  occurrence indices into `section_recesses`, never source-pocket indices. Pattern
  faces are the union of members' defining faces; frame mapping carries directions
  and the grid centre. Step levels and risers were already published in version 2.
  Existing record payloads and the K3 local-degradation behavior are preserved.

## 0.1.0-alpha.4 (2026-10-16)

### Added

- `PartDefinition.product_id`: the part's `PRODUCT.id`, escapes decoded, reported beside its
  index and display name (assemblies design D1).
- Tests on the assembly fixture downstream uses: a part read in its own coordinates, one part's
  PMI written alone (the other part's instances unchanged) with OpenCascade's reading of the
  result, and a nested sub-assembly flattened to its leaf parts.
- Python's local-degradation retry (`_take_inventory`): where the strict hole evidence refuses
  for want of one valid solid on a part whose solids are not all valid, `features::recognise`,
  `features::inventory`, `section_recess_projection` and `build_recognition_evidence` run again
  with every validity query answering as Python's degraded graph does, and holes, pockets,
  fillets, plates, step levels, risers, rectangular pads, slots, channels, prismatic pockets and
  edge-open recesses skip what Python skips there (`plates::discover_locally_degraded` is new). Corpus parts 13975 and 14052 now publish
  Python's section recesses (none; 14052's triangular pocket) instead of carrying the
  projection's refusal, and their inventories and evidence views match Python's.
- `RayCaster::hits_on` and `RayCaster::other_hit`: the hits on some faces alone, and whether a
  face other than some meets a ray within a stretch, answered without intersecting the other
  faces wherever that gives the same answer as `hits` (`None` otherwise).

### Changed

- Hidden-line projection is faster on parts whose faces stack up along the view (a thread seen
  along its axis, a comb's teeth): threaded_connector_109 renders in 4.1 rather than 23.5
  trillion instructions, cgb243 in 2.7 (draftwright #43 item 3). Every drawing is unchanged:
  each saving gives the same answer by construction. A stretch's visibility asks about only the
  faces it needs (`hits_on`, `other_hit`), skips asking its edge's own faces again when the ray
  is stopped past them anyway, and reuses a B-spline face's hits along a ray it has already
  asked; rays meet nearer boxes first; a B-spline face's grid cell is tested against its padded
  box before its triangles; a basis and its derivative come from one pass; a face domain's
  segment bins leave out segments parallel to the parity ray and stop below the ray's start.

## 0.1.0-alpha.3 (2026-10-14)

### Added

- Upgrading an AP203 or AP214 file to AP242 to add PMI now repairs two closed classes of
  defect that are also invalid in the file's own AP203 edition 2 schema, so six NIST AP203 files
  (CTC-01, CTC-02, CTC-03, CTC-05, FTC-06, FTC-09) take PMI: a `CC_DESIGN_APPROVAL` of a product
  definition becomes `APPLIED_APPROVAL_ASSIGNMENT`, and an inch or degree `NAMED_UNIT(*)` gets
  explicit `DIMENSIONAL_EXPONENTS` from its conversion factor's unit. Any other invalid
  instance is still refused. `WriteReport.repairs` and the CLI JSON report each repaired id, its
  kind and its original and new record text; every other byte is unchanged. Removing the PMI
  later does not restore the repaired records' original bytes (`docs/step-ap242.md` decision 1).
- `QUIDDITY_CORPUS=off` skips the corpus tests for a quick local run.

### Fixed

- haecceity reads hyperbola edges exactly, as one rational quadratic arc between the edge's
  vertices, when both vertices lie on the curve. Such edges were previously unresolved and their
  solids invalid, which turned off recognition on them (155 MFInstSeg models contain one).

### Changed

- The correspondence-under-motion check runs inside `tests/invariance.rs` on the same
  recognitions as the invariance check; the duplicate `cycle_xyz` corpus motion is dropped.
- The section-recess publication byte baseline is referenced on Linux, with the macOS values
  as alternatives.
- CI runs on pushes to `main`, now the only branch. Contributions are covered by a contributor
  licence agreement (`CLA.md`).

## 0.1.0-alpha.2 (2026-10-11)

### Added

- Publish `section_recesses` in `Features` JSON and as `SectionRecess` records in the
  recognition document consumed by draftwright (maintainer decision, 2026-10-11). Each record
  keeps Python's `index`, `body`, `geometry`, `classification` and `evidence`, its projection
  order and defining faces, and the existing caller/file coordinate mapping and `local` labels.
  Native recesses, uncovered prismatic pockets, passages, edge-open recesses, blind slots,
  pockets and channels use the existing reconciled projection; overlapping regions are
  published once. Existing source families and records are retained byte-for-byte.
- Schema note: this is an additive family under `quiddity-rust/recognition/2`, as for step
  levels and risers; the schema version is unchanged. Readers that validate a family
  allowlist must add `section_recesses`, `SectionRecess` and `SectionRecessRefusal` before
  updating its tag pin (the G7b reader stream). Refusals follow occurrences under the same
  family, preserving Python's source evidence and order for downstream lint warnings. Derived
  patterns remain available through the dedicated section-recess API.
  Corpus document tests compare occurrences and refusals on all 30 draftwright quality parts
  with captured Python records
  and preserve the existing verdicts for 15 incorrectly open NIST channels.

### Fixed

- Face mass no longer hangs on boundaries where the kink detector finds a new kink after every
  split (MFInstSeg 20221123_142528_16681): the kink-split budget is shared by the interval, so
  such a face now refuses (no area) instead of never returning.

## 0.1.0-alpha.1 (2026-10-10)

The first alpha: a pure-Rust port of Python quiddity's feature recognition, on haecceity, a
B-rep kernel and STEP/AP242 library that replaces OpenCascade.

### Added

- **haecceity kernel** (`crates/haecceity`, re-exported as `quiddity::kernel`): B-rep from STEP
  (via `step-io`) with face and edge provenance by `#N`; exact surfaces and curves (analytic,
  NURBS), face moments, volumes, rays and point classification, per-face geometric validity,
  hidden-line and section views for drawings (`hlr`), face triangulation (`Part::mesh`, `Part::triangulate`), a point on each
  trimmed face (`Part::face_anchor`) and the common area of two coplanar faces
  (`overlap::common_area`).
- **STEP and AP242 reading**: assemblies and distinct parts (`StepFile::read`, `read_part`,
  display names as OpenCascade XCAF gives them); a lossless Part 21 document (`p21`, byte-exact
  round trip and confined edits); the AP242 EXPRESS schema as data with an instance validator
  (`express`); semantic PMI read into a model (`pmi::read`: datums, sizes, locations, geometric
  tolerances, threads, knurls, material, general tolerances, notes, surface texture), checked on
  NIST's CAx-IF models and cross-checked against OpenCascade XCAF.
- **PMI writer** (`pmi::write`, add, replace and remove), verified by reading back
  (`pmi::verify`) and by OpenCascade reading the written files, following the maintainer's
  decisions of 2026-10-08 and 2026-10-09: material and general tolerance as specify-core writes
  them; no `mechanical_design_and_draughting_relationship` for datum feature symbols; one
  `geometric_item_specific_usage` per face; part notes as 'semantic text' and surface texture in
  AP242's surface conditions form; replace and remove of a written thread.
- **`express_rules`**: evaluated WHERE rules of the entities the writer emits (among them
  surface_texture_representation, general_property_association,
  mechanical_design_and_draughting_relationship) and the global rule
  `restrict_representation_for_surface_condition`; every written document is checked.
- **Feature recognition**: all 46 of Python quiddity's `recognise_*` entry points, each checked
  call by call against captured Python calls and over a 100-part corpus; `features::recognise`
  runs 45 families, step levels, risers and section recesses among them, as one reconciled
  inventory (Python's aggregate reconciliation); the recognition evidence view
  (`evidence_view::build_recognition_evidence`: constituent and host faces, hole-pattern members
  by position, section recesses); the section-recess family (`recognise_section_recesses`,
  `build_section_recess_document`) as library API; planar outer-profile evidence.
- **Correspondence**: revision-stable fingerprints, `correspondence::recognise` /
  `recognise_placed` (recognition in the part's own frame, reported in the file's coordinates),
  `correspond` between two revisions, and a versioned recognition document
  (`quiddity-rust/recognition/2`) for draftwright.
- **Browser builds**: haecceity runs its hidden-line work on the calling thread when no other
  thread can be spawned (wasm32-unknown-unknown), with the same results; `HAECCEITY_THREADS`
  caps the threads (e.g. 1 to time native work as a browser runs it).
- **Command line** `quiddity`: `parts`, `pmi read`, `pmi check`, `pmi write` (verified by
  reading back), `correspond` and `serve`, with versioned JSON.

### Known limitations

- Section recesses are in `Features` and correspondence but not in the recognition document
  (`quiddity <file>` lists their fingerprints without records); on corpus parts 13975 and 14052
  the family refuses where Python recovers by local degradation, and the refusal is carried, not
  published (docs/alpha1.md (b), questions 5 and 6).
- `Features` gives defining faces only and its patterns hold member copies; constituent faces
  and pattern members are in the recognition evidence view.
- The writer refuses datum targets, tolerance relations, the 'manufacturing requirement' note
  route, general tolerance tables and material density; PMI on assembly occurrences is reported,
  not modelled (`docs/step-ap242.md`).
- A thread's pitch has no place in the model and 'number of threads' is written as stated,
  pending a maintainer decision (`docs/step-ap242.md` question 6; U8).
- OpenCascade XCAF shows only the last of several part notes and no surface texture (pinned in
  `known_pmi_write.json`).
- `express_rules` evaluates only the WHERE rules named above and one of AP242's global rules
  (`GLOBAL_RULES`); it is not a general EXPRESS rule engine.
- Face triangulation refuses 2 corpus faces and the face anchor 1, each pinned in
  `crates/haecceity/tests/mesh.rs` and `anchor.rs`.
- Face moments differ from OpenCascade's adaptive integral (`BRepGProp`) by more than 1e-6 on 1358 faces
  (1345 rust-correct, 13 undetermined; `known_face_moments.json`).
- 13975's and 14052's local-degradation retry is not ported: their section-recess documents
  and recognition evidence views are refused where Python publishes (rust-wrong,
  `section_recesses/known_differences.json`).
- Every other difference from Python is listed with a verdict in the known-differences files
  the README's table names.
- CI takes 23 to 29 minutes on macOS (GitHub's 5 concurrent macOS jobs) and 11 to 16 on Linux
  (runs 38017180699 to 38031639949), against alpha 1's target of about 10 each.
