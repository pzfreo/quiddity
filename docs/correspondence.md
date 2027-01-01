# Correspondence between revisions

**Status:** design accepted with draftwright-rust's ADR R3 (2026-10-07); implemented in
`src/correspondence/` (fingerprint version `quiddity-rust/fingerprint/6`). See
[Implementation](#implementation) for what was built, the thresholds and how they were tuned, and
what is not done.

## The problem

A STEP file is revised. A hole moves, a boss grows, a slot is added, or the whole part is
re-modelled in another position. The decisions made against the old revision (a drawing's
callouts, a part's fits and datums) should carry over to the new one. There is no construction
history to follow, only two files.

Face indices and quiddity's occurrence refs are stable within one file only. So recognition
results gain revision-stable fingerprints, and a pure function, `correspond`, matches two
results.

## Fingerprints

Every recognised feature and every face gets a fingerprint in the result. It is deterministic,
serialised, and versioned (`fingerprint_version`).

- **Feature:** three parts.
  - *Semantics:* family and subtype, its intrinsic sizes (diameter, depth, width, length,
    radius, angle, as the family has them), and its pattern count and pitch.
  - *Placement:* its axis or normal, and its position in the part's frame.
  - *Neighbourhood:* its subgraph of the attributed adjacency graph (Joshi & Chang 1988). This
    covers the feature's own faces, and the faces it meets with how it meets them: surface type,
    whether each shared edge is convex, concave or tangent, and the meeting face's role (a
    planar face it enters, the floor it ends on, a boss it sits on). It is recorded as a
    canonical, order-independent signature.
- **Face:** surface type and parameters (radius, half-angle, axis), its centroid, area and
  outward normal, and its adjacency signature (the types of its neighbours, and whether each
  edge is convex or concave).

When holes overlap, a face fingerprint keeps the internal area for matching even
if the public face area is withheld. This value can be wrong. Use the public
mass query for measurements. The part frame's origin is a reference point and
can remain available when the volume centroid is withheld.

A consumer stores the fingerprint beside each decision, so the old STEP file isn't needed to
rebind.

## `correspond(old, new) → Correspondence`

### 1. Align

- **Find a rigid motion.** From anchors whose fingerprints are distinctive in both revisions,
  solve for a rigid motion: Kabsch over candidate pairs, with RANSAC. The anchors are:
  - unchanged features (a point at their faces' centroid; a pattern of holes instead by its
    members' axis line, since its centroid rises when they deepen) and unchanged faces (a point
    at the centroid, with the normal);
  - what survives of a changed face (#427): the **axis line** of a cylinder, cone or torus whose
    radius, half-angle or radii are unchanged, whatever its area; and the **plane** of a planar
    face whose neighbours are of the same kinds, whatever its area. A plane agrees only where it
    has not moved along its normal.

  So a part changed nearly everywhere (a plate made thicker: every face but its top and bottom
  changes area) is still aligned by its holes' axes and its side planes, also when the new
  revision was saved turned.
- **Accept it** when enough fingerprints agree under it.
- **Prefer the file's placement** (#514) when it explains the change about as well. CAD exports
  seldom move a part, so the files' coordinates are evidence. The identity is scored with the
  same inlier test as every hypothesis (each anchor counted once, within `position_tol` and
  `angle_tol`); it replaces the best motion when it has fewer inliers but at least
  `Thresholds::file_placement` (0.9) of the best motion's count, and at least `min_inliers`.
  (On a tie the identity already wins as the motion nearest it.) The gramil shaft shortened
  2 mm at its far end is the case: the motion matching the far end keeps 14 of its 28 anchors,
  the file's placement (the cutter end) 13, so the two are compared as they lie in their files
  and the far end's plate and slot have moved X −2, rather than the whole part moving and the
  cutter end's hole, channel and recess moving X +2. On every other revision pair in quiddity's
  and Specify's fixtures the identity keeps either all of the best motion's inliers or none, so
  no other reading changed.
- **Otherwise** use the identity and mark the result `unaligned`, which down-weights positions in
  the costs below. This is what happens when nothing survives (no three anchors agree): the
  matching then guesses by position in the identity frame, which is right only if the new
  revision was not turned, and nothing checks that.
- **Symmetry.** Another distinct motion that as many anchors agree with, and that pairs some
  anchor otherwise, makes the part `symmetric`. (A motion that differs only along what the
  surviving lines and planes leave free pairs every anchor as the chosen one does, and is no
  other alignment: the thickened plate grown up or down.) Those motions are the alternatives:
  the rival hypotheses RANSAC tried that fit as many anchors, each refined on its own inliers; on a turned part, each other turn the
  off-axis repeats vote for equally; and where every anchor lies on one line and nothing fixes
  the turn about it, the end-for-end flip about the middle of the anchors when the anchors agree with it
  too. The free turn itself changes no face map and is not enumerated. Each alternative is
  matched like the chosen motion, and a map equal to the chosen one or to another is dropped
  (at most 24).

### 2. Match the features

- **Costs:** for each family, a cost matrix over old × new. Each cost sums three weighted
  terms:
  - *semantics:* subtype, intrinsic sizes, pattern count and pitch;
  - *neighbourhood:* the distance between the two AAG signatures;
  - *placement:* axis, and position (once aligned).

  The terms do different jobs:
  - **Neighbourhood** is unaffected by rigid motion, and holds when a feature moves or resizes.
    It carries the match where position is weak, in an unaligned revision or for a moved
    feature. It also tells apart features that are alike in size and place but sit in different
    surroundings, such as a hole through a flange and a blind hole into a boss.
  - **Placement** separates what the neighbourhood can't: truly symmetric repeats, such as the
    instances of a hole pattern, whose neighbourhoods are identical.
  - When placement is down-weighted (an unaligned result) and such repeats remain within the
    margin, they are reported as ambiguous, never guessed.

  The weights, like the thresholds, are tuned on revision pairs.
- **Assignment:** one to one, by the Hungarian method, with an explicit "unmatched" column.
  A fillet chain or group can have the same centroid and neighbourhood as another.
  If every face has a unique geometric coincidence and the complete face set
  identifies one counterpart in each direction, reserve that pairing before
  assignment.
- **Classification:**
  - **carried:** low cost, and the winner clearly ahead of the runner-up;
  - **adapted:** the same feature with changed parameters, reported field by field;
  - **ambiguous:** the margin is small, typically pattern instances and symmetric features. The
    candidates are reported; none is guessed;
  - **orphaned:** an old feature with no match;
  - **new:** a new feature with no match.

### 3. Match the faces

Faces matter for datums and GD&T targets.

- **Seed** from the faces owned by matched features, and from faces that coincide or overlap
  after alignment (the same surface, overlapping by at least 80%).
- **Propagate** by adjacency signature over the attributed adjacency graph, preferring a face of
  the same surface type when breaking ties.
- **Trimmed, last:** when aligned, an old face still unmatched pairs with the one unmatched new
  face on its very surface (same placed surface and parameters) that is smaller and borders any
  unmatched new face, whose other neighbours are all partners of the old face's neighbours, and
  whose centroid is within the radius of a disc of the old face's area of the old centroid. Each
  must be the other's only such face; area and adjacency may have changed however much (#434).
- **Classify** with the same five classes as features.

### Output

The Correspondence holds:

- the `verdict`, the plain answer to "is this the same part?":
  - `unchanged`: every old feature and face is carried and nothing is new, and no other
    alignment gives a different face map. This includes a part that was only moved rigidly
    (`whole_part_moved`), a turned part whose only freedom is the turn about its axis, and a
    symmetric part that was not turned and keeps its face numbers (the chosen motion is a
    translation at most and maps every face to the same index; `alternatives` still lists the
    other maps);
  - `symmetric`: as unchanged, but another alignment fits as well and maps the faces
    differently (the part's own symmetry), and the part was turned or its faces renumbered (a
    part alike end for end, saved flipped, fills the same space). The
    chosen alignment's face map is in `faces`; `alternatives` lists the old to new face map (by
    old face index, `null` where an old face has no partner) under each other equally good
    alignment, so a caller can ask which symmetric copy it meant. `Correspondence::face_map()`
    gives the chosen map as a vector;
  - `changed`: anything else;
- the alignment, and whether it was found; for a symmetric part, `alignment.alternative_motions`,
  the other rigid motions that fit as many anchors, listed whether or not the part changed (a
  caller can say "a 180° turn about Z fits equally" from the relative motion, `m ∘ taken⁻¹`);
- `self_fit`: whether the motion taken lays every old face on an old face of the same surface,
  parameters, area and adjacency, surfaces compared exactly (the identity always does; a part
  with a freeform face never does under another motion, since the fingerprints place a freeform
  face only by its centroid). A symmetric part saved turned onto itself has not moved; a part
  whose motion does not fit it onto itself has, whatever else changed. Unlike `verdict`, it is
  answered for a changed part too. Specify's `onto_itself` compared centroids; this compares
  surfaces; on an axisymmetric alignment relative to its free line, so the turn taken does not
  matter. It is absent (`None`) in a correspondence written before it was reported;
- per old feature and face: its class, its match or candidates, and what changed;
- per carried or adapted feature and face, `moved`: whether it moved after the alignment (in the
  parts' own frames when none was found), told from exact surface data (see "Moved" below);
- per adapted face, and per carried face of an unaligned result: `trimmed`, true when it is the
  same surface in the same place with the same parameters (only its boundary changed), and how its
  surface moved where it did, past the tolerances `moved` uses: `offset` (a plane's signed move
  along its new outward normal, mm), `tilt` (degrees) and `axis_move` (a cylinder's, cone's or
  torus's sideways axis move, mm, as a vector);
- per carried or adapted feature of an unaligned result that moved: `unaligned_position`, its
  position before and after in the parts' own frames (where `changes` holds no placement);
- the new features and faces;
- a list of questions for the ambiguous entries;
- `edges`, one entry per old edge: see below.

**Moved.** A matched face moved when its surface did: a plane's outward normal turned or its
offset along the normal changed, a cylinder's, cone's or torus's axis tilted, a cylinder's axis
line left its old line, a cone's apex or a sphere's or torus's centre moved (each within
`position_tol` of the scale and `angle_tol`, after the alignment). Surface parameters are not
compared, so a resized hole has not moved. A face on an unmoved surface moved when it slid within
it with its whole boundary: its area is unchanged, its neighbours are the same faces, and every
neighbour's surface is where the old one is after the translation taking the face's centroid to
its new centroid, which moved some of them (a flat slid along a shaft, between two end walls that
moved with it). A face only trimmed or extended by its neighbours changes area, or keeps them in
place, and has not moved: the floor of a pocket with a hole cut through it, the plate top a hole
moved in. On an axisymmetric alignment the turn about the line is free (the turn taken is the
one nearest the identity, but nothing on the part fixes it), so, as the matching does,
placements are compared relative to the line: an axis by its angle to it, a plane by its offset
from the line's point, a cylinder's axis line by its distance from the line (where it crosses,
if not parallel), a point by its distance along and from the line; only a slide along the line
is told. A turned part with an off-axis hole is no body of revolution, so its alignment is not
axisymmetric (#466): the hole, resized in place, has not moved under the turn taken, the
identity. A feature moved when any of its matched faces did; `moved` is absent where nothing
matched tells, a freeform face (the fingerprints place it only by its centroid, which a trim
shifts as much as a move) or a feature with no matched face. Specify's own test also treated a
face whose centroid moved at unchanged area as slid; a centroid alone does not tell a slide from
a neighbour moving within the face, so that is not used.

**Replacements.** `replacements` pairs an old hole or hole pattern that nothing was paired with
(orphaned or ambiguous) with a new record of its family in its place: a pattern laid out again
(4 holes on a Ø60 circle become 5 on Ø48 about the same centre), a hole made another kind of hole
(counterbored, blind). The new record is one nothing was paired with, or one of the ambiguous
record's own candidates no other old record took. In place means the axes (a pattern's, its
holes') agree as lines and the placements lie on one axis line within `position_tol` of the scale
after the alignment (on an axisymmetric alignment, relative to its free line, as for `moved`);
the distance along the axis is free, since a counterbore moves a hole's faces' centre along it. Each family's pairs are assigned one to one (`assign.rs`) by the
displacement cost of that distance. Entries keep their classes; a replacement is how a caller
can read the change. Specify's own test took "the same place" as within a tenth of the smaller
radius (0.1 mm at least), slack for its rounded records: the fingerprints are not rounded, so the
tolerance is the scale's, as everywhere else, and a hole 10 mm across on a metre-scale part is
elsewhere.

**Continuations.** `continuations` lists each old chamfer that carries on round new fillets
(only when the new revision adds fillets): the old chamfer is carried, or adapted only in what
it borders (`neighbourhood`, `adjacency`), and all its faces are matched; its `anchor` is a new
chamfer of the same sizes holding all its mapped faces; its `extensions` are new chamfers of
those sizes that nothing was paired with, every face reached from the mapped ones across smooth
edges over such chamfers, and each face meeting a new fillet or bridging two reached faces that
each meet one. Filleting the complex plate's four corners carries its two chamfers round them on
six new chamfer faces.

**End chamfer trims.** `correspondence::end_chamfer_trims(old_part, new_part, new_fingerprints,
&correspondence)` needs the parts, not only the fingerprints: for each new turned end chamfer
(one conical face, new) whose every neighbour pairs with an old face on the very same surface
(plane or cylinder, by the correspondence or as the only unpaired old face there), at least one
a cylinder and one a plane, it lists the old faces it only trimmed. Every new boundary edge of
such a face off the chamfer is a retained part of an old edge (same line or circle, within its
interval, each end either the old one or shortened to end on the chamfer from inside the
chamfer's box), and an old edge lost whole joined two of the chamfer's neighbours inside that
box. The old part is placed by the alignment first, so a moved part is compared where it is now.
The gramil shaft's new 1.5 × 45° end chamfer trims its end plane and the flat beside it, whose
faces' centre moved 0.55 mm: the flat is where it was. Carried faces need no proof and are not
listed.

**Twins.** `Fingerprints::twins()` lists the pairs of records that describe one feature twice:
a pocket (`pockets`, `prismatic_pockets`) and a section recess whose faces are the pocket's walls,
the pocket having one face more, a planar floor that meets every wall. It reads the fingerprints
only (faces, surface kind, adjacency), so it is answered for either revision, and a caller
reporting changes can say the feature once. It is a method, not a field, so neither the
recognition document nor the fingerprint format changes.

**Feature map.** `Correspondence::feature_map()` is the old feature id to new feature id of every
carried or adapted feature, beside `face_map()`. A feature's id (`holes/2`) is its place in the
family's list, stable within one result only; `FeatureFingerprint::face_key()` gives the
persisted form Specify stores, `family:i.j.k` (the family and the feature's faces, ascending,
joined by `.`). Specify's ids differ in two cases: a hole pattern is `hole_patterns.<kind>:...`
there (the kind is not in the fingerprint) and its own `hole_patterns.set` groups have no
fingerprint.

**Cross-family pairing.** Only when the revisions' versions or producers differ (a saved
revision from an older quiddity, whose families changed; within one build a family change is a
reading of other faces, not a successor). After the faces are matched, an orphaned old feature is paired with a
new feature of *another* family that nothing was matched to, when most of its faces map onto that
feature's: the Jaccard overlap of the old feature's mapped faces and the new feature's faces is at
least `Thresholds::cross_family_overlap` (0.5), and strictly the best for both features (a tie
pairs neither). Fillet chains and groups are not paired (they aggregate fillets; a blend's
counterpart is the fillet). The old entry is then `adapted`, with a `family` change (old and new family), and
the new feature is no longer in `new_features`. This is the blend that a later quiddity
recognises as a fillet (0.5.4 and 0.5.5). The face map is made first, so the pairing does not
seed it. The verdict stays `changed`: a pair is a change of family.

**Edge map.** An old edge is the sorted pair of faces it joins (the fingerprints keep one
neighbour entry per face pair, however many edges the two share, so a pair joined by several
edges stands for all of them). `Correspondence::edges` lists only the old edges with no
counterpart, each an `EdgeEntry` with `old`, its convexity and a `fate` of `face_unmapped`
(a face has no counterpart), `not_adjacent` (the mapped faces no longer meet) or
`convexity_changed`. `Correspondence::edge_map(&old_fingerprints)` gives the rest: every old
adjacency not listed, mapped through the face map to the sorted pair of mapped faces, which meet
in the new revision and turn the same way.

It is exposed in the library, in the CLI (`quiddity correspond old.json new.json`) and in the
JSON-lines and MCP surface beside recognition.

## Congruence: `congruent(a, b) → Option<(Motion, face pairs)>`

`correspond` finds the likeliest motion between two revisions and tolerates differences.
`correspondence::congruent(&Part, &Part)` answers a stricter question, for identifying identical
parts (a pack's or a parts list's quantities): is there a proper rigid motion taking *a* exactly
onto *b*? It returns the motion and each face of *a* paired with the face of *b* it lands on, or
`None`. It reads geometry only, never product names or other metadata.
`congruent_with(&a, &af, &b, &bf)` is the same with the parts' `Fingerprints` already made
(`congruent` makes them with no features), so a caller comparing each product against several
groups fingerprints each part once.

- **Candidates**, in order: an exact B-rep match (`Part::same_brep` in haecceity: the same
  faces, edges and solids in order, with bit-equal defining geometry and trims) or the identity;
  the translation taking *a*'s area-weighted centroid onto *b*'s; then `align` on the two parts'
  face fingerprints.
- **Proof.** A candidate other than the exact match is accepted only when every face pairs one
  to one with the same surface type, adjacency signature, parameters and area (within 1e-7
  relative), centroid (within 1e-5 mm) and mean normal under the motion, and when samples of
  each trimmed face (0.1 mm deflection) lie within 1e-5 mm of its partner, in both
  directions.
- **Why the translation comes before `align`.** On a rotationally symmetric part, `align` can
  return a symmetry of the fingerprints that is not a symmetry of the B-rep: on a hex bolt, a
  ±120° turn of the hexagon that moves the seams. The proof rejects it, so two translated
  copies would be missed without the translation.
- **Reflections are never considered.** A mirror image is congruent only if it is also a
  rotated copy (the part is achiral). The face proof rejects a mirror image on its own; a
  candidate that is not a proper rotation is refused before it as defence in depth.
- **Only exact copies of some parts.** A part with a face whose area the kernel cannot
  integrate, or with an unresolved face or edge, matches only through `same_brep`.

## Background

- **History-based persistent naming needs the construction history.** Examples are Capoyleas,
  Chen & Hoffmann (CAD 1996), Kripac (CAD 1997), Marcheix & Pierra's survey (SMA 2002), OCCT's
  TNaming and FreeCAD 1.0's element maps.
- **Onshape's re-import matcher is history-free.** It is described by Baran & Schulz,
  US 11,288,411: exact seeds, then overlap, then adjacency-signature propagation, with the rest
  left unmatched.
- **Jones et al., "B-rep Matching for Collaborating Across CAD Systems"** (SIGGRAPH 2023) learn
  the scoring on top of that matcher. They report a residue that stays genuinely ambiguous.
- **Bidarra et al. (2005)** argue for anchoring on features rather than boundary faces.
- **Joshi & Chang (CAD 1988)** introduced the attributed adjacency graph used here for both
  features and faces.
- **Vandenbrande et al. (US 8,576,224)** align two B-reps by matching planar faces with the
  Hungarian method.

## Tests

- **Invariance:** the corpus's invariance variants (moved, rotated, mirrored) must correspond with
  everything carried.
- **Revision pairs:** a capture tool builds revision pairs in build123d (move a hole, resize a
  boss, add or remove a feature, pattern changes, a whole-part motion). Each pair has its
  expected classes, and differences get verdicts as in the other families.
- **Thresholds:** the cost cut-off, the margin and the inlier fraction are tuned on those pairs.
  No published values transfer.

## Implementation

`src/correspondence/` (2026-10-07). `quiddity part.step` now writes each family's records as
before plus a top-level `fingerprints` (and, since then, the recognition `document`,
`src/recognition.rs`); `quiddity correspond old new` takes two such results (or
two STEP files) and writes the `Correspondence`. In the library: `correspondence::recognise`,
`fingerprint`, `correspond`, `correspond_with` (explicit `Thresholds`), `congruent` and
`congruent_with` (`congruent.rs`).

`correspondence::recognise(&Part) -> Recognition` is the supported recognition entry point.
It infers the part's frame, transforms the loaded geometry in memory, recognises there and
maps records back. It does not re-read STEP. `frame` reports `Inferred` or `Refused { reason }`;
directions without corresponding file axes use unit vectors and explicit record origins.
The top-level frame is provenance only; see [schema 6 migration](recognition-6.md).
Frame selection (for #81) compares complete orthogonal sets of three direction lines. Each
distinct analytic surface gives one vote to a set when its plane normal or cylinder axis
lies within `cos(angle) >= 1 - 1e-10` of one of its lines (about 0.0008°). Coplanar planes
and coaxial cylinders of equal radius count once, including disconnected patches: plane
normal offsets, cylinder axis distances and radii match within the kernel's 1e-6 mm
coordinate floor. Splitting a supporting surface into more B-rep faces cannot add votes.
Candidates come from perpendicular material direction pairs, with the existing perpendicular
tolerance of 0.001 in cosine. The pair's original direction classes vote even when the second
axis is orthogonalised; the third line is their normalised cross product. The highest distinct
surface count wins; the file's axes win an equal count when two material directions establish
them. The winner's leading line is kept, but its roll about that line (#91) goes to a less-voted
candidate set containing the line when the box around the material in that set (every edge's
sampled points) is more than 1e-4 smaller in volume: three parallel angled slots no longer turn
their rectangular plate (14 votes against 6, box 0.53 times the slots' box). An equal vote keeps
the tie rule above. The box is intrinsic, so this choice follows a rigid motion. This preference retains the original material basis within the tight direction band;
recognition does not snap its real tiny rotations to exact coordinate axes. Publication alone
may snap a near-axis motion when no part point moves beyond the coordinate floor (#70).
Within a winning set, area within the legacy cosine-0.999 angular band ranks
its axes, followed by the exact class signatures; face offsets orient them. Area is summed
independently about each line, so nearby directions remain distinct and face order does not
choose their representative. This retains the aligned rc/rd axis order. Counts keep a large minority angled surface from choosing the
frame's roll; tight direction matching keeps real 1° features distinct, independent of STEP
face order. A rigid motion carries the intrinsic frame unless the moved file axes win this
vote. Parts with only one established material line retain the axial gauge, including its
unobservable roll; this rule does not invent a second material direction.

The CLI, service and recognition document use this same route. `recognise_placed` is removed.
Caller-space recognition, discovery, inventory, context construction and evidence builders
are crate-private by default. Record types remain public at their existing paths. The legacy
`frames::prepare_framed*`, `working_part`, `FramedPart` and `FramedError` helpers and the
`RecordFrame::CallerSpace` variant are private to crate tests. Caller-space recognition,
discovery and inventory are implementation details; tests exercise them internally. Rust
snapshots own the regression record; see [development](development.md#regression-snapshots) for regeneration and review.


### Fingerprints (`fingerprint.rs`, version `quiddity-rust/fingerprint/6`)

Version 5 fingerprints use recognition's boundary policy: a face uses its STEP master trims
when a selected pcurve deviates from the 3D edge beyond the face's STEP uncertainty, and uses
projected 3D edges otherwise. Public mass properties use the declared masters; regenerate
earlier fingerprints from their STEP geometry before matching.


- **Features** are read from each family's serialised records through an explicit table,
  `FAMILIES` in `fingerprint.rs`, keyed by the family's field in `Features`. It lists every field
  path of the family's records (`cbore.diameter` into a nested record, `section.segments[].radius`
  into each item of a list) with its role, and a field takes the role of the longest listed path
  leading to it:
  - *size*: an intrinsic size by its path; several numbers (a gusset's two legs, a ramp's
    half-widths, a pocket's arc radii) are ordered by the frame or the record's canonical order,
    so they are kept smallest first as `<path>.<i>`;
  - *trait* (the subtype): a string, boolean or null; a nested record's presence (a counterbore);
    a list of strings, sorted and joined. Pattern families of untagged variants add their shape
    (the record's field names);
  - *count*: a list of member records, by its length (a pattern's `count`, a thin wall's `pairs`,
    a void's `openings`);
  - *axis* and *placement*: the first axis field present (a vector or an axis letter) is the
    feature's axis, an axis letter of a record read in an inferred frame taken through the
    frame's motion into the file's axes. A step level without `height_axis` is a height along
    the frame's z, so its axis is the frame's z (#564). Fingerprints made before #564 read a
    level's axis otherwise, so across fingerprint versions or producers a step level's axis is
    not compared; positions, frame-aligned bounds, spans, directions, axis letters and signs
    move with the part and are otherwise not compared. Placement is the axis and the area-weighted
    centroid of the defining faces; derived families (hole and gusset rib patterns, the table's
    `members`) take their members' faces;
  - *derived*: read only through sizes the family derives from them, unchanged by motion: a
    plate's `thickness` (hi − lo), a turned step's `length` (hi − lo), a gusset rib's `thickness`
    (its bounds), a through step's two section legs, and an edge-open pocket's or recess's
    `run_length` (its run interval), `opening_width`, wall or straight-segment lengths and arc
    sweeps (absolute, since a sweep's sign follows the section's handedness in the frame);
  - *ignored*: face and body indices, sampling diagnostics (a void's grid pitch and sample
    counts), a fit's residual, a thin wall's heuristic history hint.

  `fingerprint` panics on a family missing from the table, or one with neither defining faces
  (`Features::defining`) nor members: a wiring defect. `tests/internal/wiring.rs` recognises every STEP
  fixture and corpus part and fails on a family not wired that way (defining-face lists one per
  record), on a record field with no role, on a table path no record has, and on a feature whose
  fingerprint has no size.
  - *neighbourhood*: in draftwright's bridge format, with the arc labels below (which depart
    from the bridge's on nearly tangent edges).
- **Faces:** the effective surface type (a B-spline exactly a plane, cylinder… counts as one),
  its intrinsic parameters, axis or outward normal and support point, area, centroid and mean
  outward normal (`Part::face_moments`, the boundary quadrature of `face_mass`), neighbours with
  their arcs, and the sorted adjacency signature. Two departures from the kernel, both for
  invariance: a pair of faces whose shared edges all have normals within 1e-3 (1 − cos, about
  2.6°) of parallel is recorded `smooth` (all within 1e-3 of opposite, `unknown`), a departure
  from the kernel's labels and so from the bridge's (a genuine crease shallower than 2.6° reads
  as smooth), because the kernel's convex/concave call there follows round-off
  and changed with a mere translation on nist_ftc_07, mfcadpp 11512 and sm-hanger; and a face
  whose quadrature gives no area (nist_ftc_10 face 174, stream F's defect) has an unknown area
  and its edge samples' mean as centroid.
- `scale` is the square root of the part's area, which motion leaves unchanged.
- **Versions.** 2 (2026-10-08, review finding H5) replaced version 1's global list of 32 size
  names, under which any other numeric field, a field nested two deep and the items of a list
  were dropped: every plate, edge-open recess and interior void had no sizes, so a resize of one
  was carried without a trace. Version 2 adds those sizes (and the gusset rib, turned step and
  through step ones above), drops version 1's traits from incidental fields (a chamfer's corner, a
  thin wall's history hint, a groove's profile key) and counts a thin wall's face pairs rather
  than its unpaired faces.

Version 3 retains the complete size catalogue and changes recognition measurements:

- Hole and recess dimensions are measured before position publication. Decimal half-way
  measurements within the kernel coordinate floor use ties-to-even consistently.
- Equal pocket wall separations retain all walls and use original face identity to select
  an interpretation. Equal distinct hole mouths use the original cylinder support direction.
- Groove supports are joined to each floor end symmetrically, including overlapping bands.
  An independently proved helical root remains in its thread record.
- Void samples use a box-centred lattice with stable cell counts at integral pitch ratios.
  Unproved chamber candidates retain their complete data in diagnostic document records;
  refusals make no recognised feature claim and have no feature fingerprint.
- Plate face bands use their extreme-plane midpoint and retain unrounded coordinates,
  so thickness is a difference of intrinsic measurements rather than published grid positions.

Version 4 (quiddity 0.5.0, #254) carries the values that changed within version 3 after
it was introduced: the measurement and claim changes of #71, #92 (merged families),
#84/#85, #100, #118, #134 and the interior-void changes of #189 (see the changelog). It adds no
fields. Stored version 3 fingerprints recorded those values at different times and do
not say which, so they are not comparable with version 4 and are not migrated.

Version 5 (quiddity 0.5.6, #317) has the same fields as version 4. Face and solid measurements
are taken on the STEP-selected boundary, so some faces' area, centroid and normal (and what is
derived from them) moved.

Version 6 accompanies [recognition 7](recognition-7.md). A reader of a saved recognition
result extracts only its fingerprints. This version change makes older readers refuse the
new result. The measurements are unchanged. Group ids and neighbour face
indices are ignored. Link kinds remain traits.

**Regions (0.7.8, #986).** Where a flat face of the file bounds several separate regions, each is
recognised as a face of its own, and the fingerprints have one key more, `regions`; in every other
part it is absent. `regions.faces` has an entry for each region of such a face: its `index` (the
first region has the face's number, the others follow the last face), the `face` it is in, its
`area`, `centroid` and `neighbours` (by region where a neighbour has several). `regions.features`
gives for each feature on such a face, by id, the regions it is on. With these `correspond` makes
one run as if the file had separate faces, and the whole answer rests on its motion. `faces`, and every
face number in the result, stay the file's: a face gets the new face that it shares most area with by
its matched regions, and each new face goes to one old face. Two features on two regions of one face can have the same `face_key()`. The
version doesn't change: readers before 0.7.8 ignore the key and answer as before. Fingerprints whose
`regions` contradict their `faces` or `features` are refused as `Malformed`.

**Rule.** The version changes when the format of the fingerprints or their enclosing
recognition result requires older correspondence readers to refuse it. A change that only moves
measured values does not bump it. `correspond` reads
every format in `READABLE_VERSIONS` (now `/4` and `/5`, besides the current `/6`), so fingerprints stored
by an older quiddity compare without being made again. Fingerprints also record their
`producer` (`quiddity <version>`, absent in sets stored before it was added), because a fix that
keeps the format still moves measured values. The looser comparison below applies when the two
revisions' versions differ *or* their producers differ (a missing producer differs from a present
one; two missing producers of the same version do not). Then
three fields of a *face* compare at the looser `Thresholds::cross_version_rel` (0.03; chosen from
`/4` and `/5` of the same files, see its documentation: only a few curved, trimmed faces moved,
by up to 2% in area on most parts, 11% on one): its area (relative 0.03), its mean normal (0.03
rad) and its centroid (0.003 of the scale). Nothing else is loosened: surface type and
parameters, a face's axis and support, adjacency, and every feature's sizes, axes and positions
keep their usual tolerances, so a hole moved by a fraction of a millimetre is a change whatever
the versions. The one exception is the position of a `freeform_surfaces` feature, which is its
face's centroid and takes the centroid tolerance. A face's support is not compared at all (a plane's or cylinder's is an arbitrary
point on it). The result's `fingerprint_version` is always the
current one. A format outside the list (`/3`, or one this build does not know) is refused with
an error asking for the part to be re-fingerprinted from its geometry; there is no migration.
The refusals are typed: `CorrespondError::UnreadableVersion { which, found, readable }` for a
format this quiddity does not read and `CorrespondError::Malformed { which, reason }` for
fingerprints that do not hold together (a bad scale, a face index out of range). The JSON-lines
service reports them as the codes `unreadable_version` and `bad_document`; the Python module
raises `ValueError` with the same text for both. `READABLE_VERSIONS` is a `&[&str]`.
A new feature family that an earlier version did not produce (fillet chains and groups) is not
counted as a change when the old side has none of it.
The Rust snapshot owns the regression record; independent geometry and motion references
remain mandatory. Python-written fingerprints remain readable test inputs.

### Correspond

- **Input**: fingerprints read from a file are checked before use, and refused with an error
  rather than indexed out of range: the version, a finite positive scale, each face at its own
  index, and every face a feature or a face's neighbours name among the faces (review finding L2).
- **Align** (`align.rs`): candidate pairs are features and faces whose motion-free fingerprints
  agree, then the surviving axis lines and planes of the faces left without one, with at most
  four candidates either way; hypotheses come from every pair and triple of pairs (or 3000 of
  each, sampled deterministically). Each is solved in two steps: the rotation by Horn's
  quaternion method (Kabsch without reflections) on the anchors' directions and the offsets
  between them that no motion changes (point to point, line to point, across two parallel lines,
  along two skew lines' common perpendicular), every way of pairing the lines' unsigned
  directions; then the translation in least squares, each point fixing it fully, each line
  across itself and each plane along its normal. A sample that leaves a translation free (two
  parallel lines alone) fixes no motion. An anchor agrees when its point lies within the
  tolerance of its partner's point, line or plane and their directions agree. The most inliers
  win, then the smallest residual, then the motion nearest the identity (the smaller
  `3 − trace R + |t| / scale`). Two motions within the position tolerance as a fraction of the
  scale of each other there (a symmetric part's twins: a quarter turn either way, or a half turn
  about either of two axes) tie, and the tie is broken so that neither the order the hypotheses
  are tried in nor round-off (which differs between platforms) decides it. First the motion that
  takes more faces onto the face of the same number wins (counted over its inlier anchors that
  are faces, or what survives of them): exporters usually keep the face order, so the twin that
  keeps the numbers is the likelier. Then the motions alone: the rotation's entries row by row,
  then the translation in scales, the first that differ by more than the same margin, the
  smaller first. The same rule picks among a turned part's equal turns
  and the free turn's candidates (#503). A hypothesis whose anchors all lie on one line leaves
  the turn about it free, so it counts as near as its nearest turn (the rotation turned as near
  the identity as it goes, and the translation along the line): a part compared with itself is
  then never taken end for end. Risers and step levels are read in the frame's axes (along a
  height axis that may be x, y or z, with their spans across it), so they fit only a motion that
  takes each axis onto itself up to its sign: between two motions of which one does not, only
  the other inliers are compared, so a symmetric part's twin that keeps the axes does not win
  over a nearer motion that turns them by them alone (corner-bracket-2020 turned 90° about X).
  Rivals for `symmetric` are counted as before, every inlier. Neither this count nor the margin
  is transitive: where hypotheses would beat each other in a cycle, the first kept wins, in the
  fixed order hypotheses are tried.

  When every agreeing anchor lies on one line (a turned part), the anchors
  leave the turn about it free. The turn is then fixed from the off-axis repeats (features and
  faces alike with up to 64 candidates): each pair votes for the turn taking the old item onto
  the new one, and the turn most old items agree with wins. A part with k-fold symmetry about its
  axis has k such turns (`fold`); the one giving the motion nearest the identity is taken. With
  no off-axis repeats, the turn giving the motion nearest the identity is taken, as for any
  symmetric part (#466; before, whatever turn the solve's tie gave, a half turn for a block).
  The alignment is then *axisymmetric* only when both revisions are bodies of revolution about
  the line: every plane square to it, every cylinder, cone and torus with its axis along it, and
  every sphere centred on it, within ten times the position tolerance and the angle tolerance
  (the margin the line itself is found to); a freeform face does not count against it. Then
  positions are compared by their distance along and from that line and directions by their
  angle to it. Otherwise (a block whose anchors happen to lie on one line, a shaft with one
  off-axis hole that changed) the faces off the line fix where everything is under the turn
  taken, and the part is compared under it. `symmetric` records that another motion fits as
  well, or that the anchors leave the turn free.
- **Features** (`mod.rs`, `assign.rs`): per family, cost = semantics (trait mismatch and mean
  relative size difference) + neighbourhood (multiset distance) + placement (half axis, half
  position). Aligned, a displacement costs its logarithm in tolerances (so millimetres separate
  repeats); unaligned, it is linear and weighted 0.1. The Hungarian method runs on the (old + new)
  square with an unmatched option at half the cut-off. A match is ambiguous when forcing another
  candidate (or none) costs less than the margin more; the duals' reduced costs bound that, and
  only the candidates under the bound are solved again. Matches are carried when nothing changed
  within the tolerances, adapted otherwise with the changes field by field. Unaligned, there is
  no common frame, so placement is left out of the changes: carried then means unchanged in
  everything but placement (an unchanged face that moved is carried).
- **Faces** (`faces.rs`): seeds are faces on one surface after alignment that overlap (estimated:
  areas within 80% and centroids within 20% of the smaller face's size; the fingerprints carry no
  boundary to intersect), then the faces of carried and adapted features assigned within each
  pair. Propagation pairs an unmatched face next to a matched one with an unmatched face next to
  its partner across an edge of the same kind, costed by the face cost plus the share of its
  matched neighbours whose partners the candidate does not touch; a pair is taken when each is
  the other's best by the margin. What remains is assigned per surface type under the feature
  rules (up to 400 faces a type), then propagated again.

### Thresholds and how they were tuned

`Thresholds` (`src/correspondence/mod.rs`) documents each value. In short:

| Threshold | Value | Basis |
|---|---|---|
| `same_rel` | 1e-6 | round-off: moved analytic fingerprints agree to ~1e-9 (except the kernel's sphere-pole areas, below) |
| `freeform_rel` | 1e-3 | B-spline quadrature moves with placement by up to ~2e-4 |
| `position_tol`, `angle_tol` | 1e-5 × scale, 1e-5 rad | round-off, far below a design change |
| `anchor_candidates` | 4 | keeps two- and four-fold symmetric faces as anchors |
| `turn_candidates` | 64 | a turned part's off-axis repeats (24 alike holes on the spool's two flanges) vote for the turn |
| `min_inliers`, `min_inlier_fraction` | 3, 0.5 | aligned revision pairs keep ≥ 55% (with the surviving lines and planes) |
| `file_placement` | 0.9 | the file's placement kept at ≥ 90% of the best motion's inliers: gramil_shaft shortened keeps 13 of 14; every other fixture pair has the identity at 0 or equal (#514) |
| `placement_reach`, `unaligned_placement` | 0.25 × scale, 0.1 | a whole-reach move costs 1 |
| `cutoff` | 1.0 | matched revision costs are 0.06–0.5 |
| `margin` | 0.05 | unaligned swaps: 20 mm apart 0.064 (kept), 5–10 mm 0.016–0.032 (ambiguous) |

### Validation

`tests/internal/invariance.rs` reads every corpus part under translation and principal rotations,
checks the same feature faces, then checks correspondence on the same readings. It also
checks recognition under a generic rotation in the part's inferred frame. The ledgers pin
all remaining differences; a stale entry or an unlisted difference fails. Analytic tests
cover tolerance boundaries, measured half-way sizes, reflected sample lattices, and plate
thickness under a translation smaller than its former position-publication grid.

`tests/internal/correspondence.rs` checks the frozen revision pairs: dimensions, added and removed
features, changed patterns, rigid whole-part placements, and unchanged source face claims.

The ten revision pairs exercise these results: moving a hole adapts its position; resizing
a boss adapts its diameter; adding a hole makes it new; removing a hole or boss orphans it;
moving the whole part carries every feature and face; moving the part and one hole adapts
that hole; growing a four-hole row to six adapts the pattern count and adds two holes;
resizing a fillet adapts it; and thickening the plate is aligned by its holes' axes and side
planes (#427), adapting every hole by depth and both rows by position. Enlarging the four
corner holes of a plate symmetric under three half turns (`symplate`) is aligned and
`symmetric`. The test checks
the unchanged features as carried and the carried features' faces (patterns aside) against
their partners. Its exact expectations and listed verdicts remain in the fixtures.

### Limits

The remaining section run-interval publication cases are explicitly pinned in
`references/correspondence.json`: absolute endpoints still use the public three-decimal grid.
Fixing them requires an intrinsic run-length representation or a versioned frame origin
along the run. The recognised geometry and its current sizes remain visible in the output.

Mirrored revisions are not aligned: the motion model uses proper rotations. Families
explicitly read along world Z change when the caller rotates Z away from the part; default
recognition uses the part's inferred frame. Symmetric geometry can still leave correspondence
between equivalent repeated copies undetermined.

Face overlap is estimated from fingerprint areas and centroids, rather than intersecting
the faces' boundaries. The cut-off has not been stressed by a competing removed-and-added
pair in one family; such a pair may be classified as an adapted feature instead of an
orphaned feature and a new one.

The fingerprint content changes across this stack before the final version bump. Merge
the seven layers together so version 2 fingerprints with intermediate semantics are never
released independently.

For #134, boss placement is the complete measured axial midpoint, and plate placement
restores the projected strips removed from its skins by proved convex edge treatments.
These two families' neighbourhoods contract those treatments to their supports.
These intentional value corrections stay in fingerprint format `/3` (as for #71/#92);
face fingerprints still describe the physically trimmed geometry. An aligned matched
plate seeds mutually unique skin planes without requiring their areas to remain alike.
