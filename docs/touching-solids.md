# When two solids are proved to share nothing

This is the argument behind `crates/haecceity/src/volume/touching.rs` (#954). The code names its
marks: S1, R3, C9, "section 4". Change neither without the other.

## 0. The claim

A and B are solids, C is what they share. T = 2e-6 mm. If every check passes, `common_volume` gives
0, and this holds:

1. Straight inside any **examined** wall, C ends within `eta`, 1e-8 to 1e-7 mm, or within the
   depth `t` of at most T where a cell is asked point by point (C21). What lies beyond the next
   surface is told by other walls.
2. The points of C deeper than T, that is, further than T from its boundary, fill at most `V =
   a^1.5 / (6 √π)`, with `a` from section 5. V is below 1e-8 of the smaller solid and below 1e-3
   mm³ (`HIDDEN`), or there is no proof.

The public docs promise 2e-6 mm of thickness, more than the argument needs.

What is taken for granted: a solid's faces meet only at their edges. Checked: each is one whole,
valid solid with a known positive volume, before anything else is told of it, and has at most 64
faces near a box.

## 1. Which walls

- The **cores** are boxes that together hold all of C. First there is one, round the overlap of both
  solids' boxes; it is halved where it must be. Walls that miss all cores are left out. All others
  are examined in each core they reach, of both solids, also where a wall runs deep inside the
  other solid: the point asked is inside there, and there is no proof. The first box takes both
  solids' boxes as true. The box of a solid with a face read as the other piece (#976, #992) can be
  too small, and then so can this one; `common_volume` says so in its docs.
- The **region** of a core is a wider box round it. Every face that reaches it must be flat or
  cylindrical.
- **K1.** A face reaches a region if its box does (C19) and its surface comes as near to the
  region's middle as the corners are. That distance is a lower bound, for a cone with both its
  halves and for a torus that cuts itself with both its circles. It is widened by as much as the
  face's box.
- **K2.** A core is left out where one solid has no face that reaches its region and is outside
  there: C has nothing in it. No wall runs through the region, so all of it is on one side. That it
  is the outside is told by a part of it past the solid's box, or by the `Classifier` at two places.
  But only for a solid whose faces are all flat, round or conical: which part of another surface a
  face is can be read wrongly, and with it the solid's box (C19) and the side of a point far away.
- **K3.** A core is also done where the surfaces of one solid's faces reach it, but not the faces,
  and the solid is outside there. The part of a surface in the core lies round the place nearest to
  the core's middle, within the core's diagonal, and is one part if that is at most a quarter of
  the radius. If no edge runs there and the place isn't on the face, none of that part is.
- **K4.** A core is halved where a face of another kind reaches its region, or where a solid that
  isn't shown to be absent has no point to ask from. Both halves are kept, with their common side,
  so nothing gets lost between them. There is no proof where a core gets too small (as the region is
  wider, or a tenth of it) or after 4,000 cores.
- **S2.** Every cell lies in the region made smaller on all sides by the greatest depth asked, and
  every point asked lies there too. A way along a wall (C4) stays in the region as well, all
  along and not only at its ends. So no unknown surface can matter.
- **C19.** A box must be a true bound. Points on an edge follow it to a quarter of `edge_tol`, by
  the hull of its control points. A face's box is widened by `edge_tol`, by twice what its edges
  stray from their faces (C), and by how far edge ends lie off their curves (B). A free-form face
  counts with all its control points. No proof: where the sampler stopped before it had shown that
  an edge near, one that sticks out of its face's box, or one of a cone, sphere or torus follows
  its curve (A); where a near edge ends more than 1e-6 mm off it (B); where a face has no parameter
  domain (D), or its surface is an offset or wasn't read. A ball, torus or free-form face read as the
  other piece (#933, #992) can have too small a box as well; so such solids are never left out by K2.

## 2. Cells and pieces

A wall's surface is divided until in each cell every surface of the other solid is one of three:

- **ON:** within `eta` all over the cell, at a slope of at most 0.05 (S6, R1+). `eta` is the least
  from 1e-8 to 1e-7 mm that settles the cell (C4).
- **LINE:** it crosses the wall in one line of the cell.
- **CLEAR:** more than 2 `eta` away all over (S3).

The surfaces of the wall's own neighbours draw lines too: the wall ends there. At most two lines
run through a cell.

- **C1.** Round every line lies a strip where the surface is at most 2.1 `eta` away. It is booked.
- **S1.** The strips' borders pass the same tests as the lines: graphs over one side of the cell,
  rising, falling or running from end to end, crossing at most once. Then each piece between them
  is one part and reaches the cell's border. A piece with no part on the border outside the strips
  lies wholly in booked strips.
- **C5.** Two lines square to each other: each runs from side to side, and the product of their
  leans is at most 0.9. Then they cross once, and each of the four pieces holds a corner.
- **C6.** Two lines whose strips fit in one no wider than T count as one.
- A touching surface of the other solid needs no line: it is ON near the contact, CLEAR further
  off.
- Where two walls of one solid touch along a line, or one wall is split along an edge (C12), the
  line is a plane square to the wall. The two may miss each other by 1e-8 mm anywhere in the region
  (R3). If they miss by more, up to 1e-5 mm: no proof. The step between them counts as a surface;
  as a point is asked 2.1 `eta` clear of all surfaces, it lies before the step.

## 3. One point tells for a piece

Under a piece, between `eta` and the next surface that isn't ON, no surface of the other solid
runs. That body is in one part, so it is wholly inside the other solid or wholly outside. One point
of it is asked, 1e-5 to 1e-3 mm deep, at most a hundredth of the least radius near. All sheets
count (R1), and the way down must stay clear of them all along, not only at its ends (C11).

- Outside: the piece is examined.
- Inside: no proof.
- Not told: the cell is divided, and booked once it is no wider than T.
- A piece that isn't on the wall needs nothing.

A point may be asked elsewhere in the same piece, along a way that crosses no strip (C4).

### C21. Point by point

Where a round wall runs out beside flat ones, several surfaces nearly meet all along a line, and no
cell there settles by the order of its lines. Such a cell is asked for this instead: for every point
p of the face in it there is a depth t, above 0 and at most T, at which the point q straight under p
isn't inside the other solid. That is enough for section 4: a ball deeper than T that touches the
wall at p would hold q.

One t is taken for the whole cell, the smallest that will do. At that depth the side of q to some
surfaces of the other solid is known all over the cell; at most three are open. Each combination of
the open sides must be one of:

- **A. Impossible.** A sum of the signed distances, with factors that are nowhere below 0, is below 0
  all over the cell by more than the round-off. The sum is bounded as one function, to second order
  with a bound for the rest. So no point has those sides.
- **B. Free.** A way leads from all of the cell to a place outside the other solid, and along it no
  point changes its side to any surface, each taken without an end. The place is at least 1e-5 mm clear
  of them all. A second way, in another direction or of another length, must say the same.
- **C. Off the face.** The same kind of way, along the wall, leads to a place beside the face. There
  only the face's own edges count, and only those that come near the way. Or the sides of p and q
  can't go together (A).

What is booked: a strip along each of the wall's own lines, as wide as the edge strays or as the two
surfaces differ, and only where t and that difference are at most T together. In cells of size T, and in
pieces narrower than T, places are asked along five lines across the cell each way, or along the
narrow piece: one in every stretch that the surfaces cut them into, at depths 1e-7 and 1.9e-6 mm. If
one of them lies in both solids, there is no proof.

**The deep part.** What is told with t above 1e-7 mm is added up by itself, depth times area. It must
stay below 1e-8 of the smaller solid and 1e-3 mm³, beside the same limit for what is booked along
edges (section 0). So a small solid may not be proved where a larger one of its shape is.

The ways tried and the points asked are counted too. Past either limit there is no proof.

**In two rounds.** First no cell is asked this way, and nothing of this section applies: neither its
limits nor the places asked in small cells and narrow pieces. Only if that proves nothing, all is
asked again with it. So what the first round proves doesn't hang on the second. Where the first finds
a point that lies in both solids, there is no second.

## 4. The ball

Take a point of C with depth r > T. The open ball of radius r round it lies in both solids and
touches the boundary of C at a point p of, say, a wall of B.

- a) p in an examined piece: the points straight inside the wall from p, up to 2r deep, lie in the
  ball, so in A. But those just deeper than `eta` are outside A. A contradiction.
- b) p on the border of one: the same, by the limit, for the ball is open.
- c) p on an edge of B: the ball lies in B, so the edge is reentrant. If its walls turn by at most
  120°, one of them makes at most 60° with the direction to the ball's middle, and a) applies to
  points of that wall beside p, if it is examined there.
- d) p at a corner: no such bound holds. Every near corner is booked.

So p lies on what is booked.

**K5. Several cores.** p lies in C, so in a core that isn't left out: next to p both solids have
something. It may be any core that holds p. Only the wall round p is spoken of in a) and b), so what
the ball holds beyond that core doesn't matter. In c) the points beside p may lie in the next core.
There they are examined or booked too, as that one holds p as well and so wasn't left out.

**L**, the booked length, counts every near edge that isn't shown to be convex (C2). Convex is
shown where the sine between the walls stays above 0.02 all along, and at four places both walls
are seen to run back from the edge. The sine is taken at 257 places and changes by at most `h (1/R1
+ 1/R2)` over a stretch h (C15). For splines h is bounded by the greatest speed (C18). A touch line
or split counts for nothing where the strip beside it is at most 2.5e-8 mm wide on each side (R3b);
a ball can't touch so low a step but at its inner edge. Wider booking beside one adds its length.

## 5. How much can lie there

The points of C at depth exactly T whose touching points are booked cover the boundary of the core
of C. They are the booked walls moved in by T, with fans at edges and corners:

`a = 1.005 (M + π T L) + 8 π T² N`

M is the booked area of both solids' walls, N the number of near corners. Both, and L, are sums over
all cores: what is near two of them counts twice, which only makes `a` larger. The cores aren't
judged one by one, for one part of C can touch what is booked in several, and V grows faster than
`a` (K6). Moving a wall by T changes its area by less than 0.5 %, as no radius is below 1e-3 mm. A
line bends at most `(1/R1 + 1/R2) / sine` (C14). Where that isn't shown to stay below 1 / 1e-3 mm,
the length counts three times and one more corner: the points at distance T from a connected curve
of length l have at most `3 π T l + 4 π T²` of surface, by Kneser's inequality for parallel sets
(C18). Of all bodies with a surface a ball holds the most: that is V. How the rest of C's boundary
came to be doesn't matter, nor do several parts or cavities.

## 6. Edges off their surfaces

The wall is cut at the surfaces' lines, the file's edge may lie beside them. What lies between is
booked.

- **S5.** How far an edge strays from a surface is bounded, not sampled: for a spline on each knot
  span by Markov's inequality.
- **R5.** Along a touch line the edge is compared with that line itself. Any other edge lies where
  the neighbour is at most twice the sum of the edge's strays from both walls away: that strip is
  booked, also where the walls are tangent. A cell wholly in it is booked whole.
- More than 1e-6 mm off a surface, or 1e-5 mm off a touch line: no proof.

## 7. What is booked

Cells no wider than T across their lines (C8); strips round lines; pieces narrower than T, by the
greatest distance between their two lines (C7); L; corners. At most 60,000 cells and search steps
(C17) are looked at, over all cores. The search ends as soon as more is booked than section 0
allows: what is booked only grows.

## 8. Which side a point is on

From the point a segment runs to a near face, within the region. The first face it meets tells. No
answer: where it meets one near an edge or at a flat angle; where two walls within 1e-6 mm show
different sides (U1); from a face whose two sides weren't confirmed by the `Classifier`.

- **C9.** Near one edge, where its chords don't tell, a point is moved straight away from the
  nearest point of the exact curve, to where they do. It must be at least 1e-5 mm off the edge.
- **C10.** The seam of a cylinder is no edge of the wall.
- **U2.** Only the last 256 settled places are tried.

## Round-off

**R4.** No coordinate or radius above 1e5 mm. Every distance bound is widened by 1e-9 mm, every
slope by 1e-9 / R.

## Known limits

No answer, though the solids only touch:

- small solids where much of the contact is told only with a deep t (C21);
- mitred joints whose rounds run into each other at a corner: the count ends first;
- rods almost parallel, about 0.2° or less;
- a solid that touches itself, so that it has no thickness there or three or more walls meet at one
  edge;
- contacts off by more than about 1e-7 mm. All those measured in our own files are exact to 1e-10
  mm, but they come from springrep, Open CASCADE and one NX file. Other commercial programs weren't
  measured. Turned parts written with 6 or 7 decimals will probably get no answer: that is
  reasoning, not measured;
- cones, spheres, tori or free-form faces where both solids are near;
- such faces elsewhere, if the solids are turned out of the axes: the cores follow the axes, so they
  fit worse, and there can be too many.

The promise doesn't cover the older answer of `common_volume` where the solids' boxes don't meet.
That goes by points on the edges alone and can miss an overlap up to about 2e-4 mm deep for each
solid with spline edges, more where edges lie off their faces.
