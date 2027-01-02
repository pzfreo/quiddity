# Shared dimension requirements (slice 1, #141)

`quiddity::dimensioning` decides which manufacturing dimensions a prismatic part
requires. It has no sheet, view, label, units formatting, lane, placement, or editor
scheme. Recognition and the existing CLI are unchanged. Specify and Draftwright
integration belong to their own repositories.

```rust,no_run
use quiddity::{dimensioning::{Input, Policy, plan}, read_step_file};
let part = read_step_file(std::path::Path::new("plate.step"))?;
let input = Input::from_recognition(&part, vec![], Policy::default())?;
let (required, conveyed) = plan(&input);
# Ok::<(), Box<dyn std::error::Error>>(())
```

`cargo run --release --example dimension_plan -- plate.step` prints the typed input,
required set and conveyance records as JSON. This is an example, not a new CLI path.

## Input and coordinates

`Input::from_recognition(&Part, Vec<Datum>, Policy) -> Result<Input, String>` infers
the part frame, names its directions by their nearest file axes (positive towards
those axes when this remains a proper rotation), transforms the part in memory,
and runs recognition. This geometric convention chooses the height direction
that Draftwright's front projection uses without introducing views. A strongly
rolled frame whose nearest signed axes would reflect it retains the recogniser's
proper representative. Face indices remain those of the caller. Coordinates are
in **that part frame**, in mm; `input.frame.to_world(point)` recovers file coordinates.

`Input::from_recognition_with(&Part, &Recognition, Vec<Datum>, Policy)` builds the same
`Input` from a recognition the caller already holds, so recognition does not run twice.
Pass `correspondence::recognise` of the same part.
Frame refusal is an error. Recognition and its normal frame API remain unchanged.

Planned straight hole depths (blind bore, counterbore, spotface and outer steps) start
where the hole axis intersects a sloping planar entry face. They use that axial
distance to the existing deep station, rounded to six decimal places. Perpendicular
entries retain their recognised readings. Nonplanar entries retain the trimmed
cylinder extent because no entry plane defines a unique intersection. Hole location,
through traversal lengths and recognition measurements keep their existing meaning.
The Python bindings expose recognition, not dimensioning plans, so their depths
continue to match the Rust recognition API.

The adapter supplies `holes`, `sizes`, `patterns`, all principal `planes` (including later-slice
planes for datum lookup), `steps`, `cartesian_envelope`, `deferred`, `round_axes`,
`bounds`, `datums`, `specified` and `policy`. `StepLevels` contains the ladder axis,
its accepted height supports and its shoulder planes, located from their axis's origin. `Deferred` contains a face-derived id,
faces and the owning family. A deferral counts an ownership claim, not a dimension:
several recognised families can describe the same face. A turned/round or whole-stock
envelope has three deferred Cartesian extent claims, dropped for the axes its length and outer
diameter state. A corroborated cylinder
whose two radial diameters exactly fill the box establishes a round envelope even
without a turned-step record (for example a threaded axial body). `sizes` holds recognised
feature sizes other than holes': each turned step's diameter on its cylinder faces, which the
plan states as `dim:turned_steps:<faces>/diameter` (a planned feature is no longer deferred).

The ladder axis comes from the **file orientation**: the inferred frame's directions
are named by their nearest file axes, and its Z direction is the height ladder.
Rotating the file can therefore choose a different ladder direction; this is the
same geometric convention as Draftwright's default front projection, not a layout
choice or a claim of rotational invariance for the requirement grammar.

The height ladder uses only interior horizontal support proposals (0.5 mm clustering,
1% projected area, interior margin min(0.6 mm, a quarter of the body's height)). Clustering
only finds the levels: each height is one exact principal plane station, so a cluster over
several planes gives one height per plane, a riser shoulder on no plane (a ramp's end) sits on
the exact bound of the faces ending there and carries them (and a plane of the body at that
station) as its physical faces, and a level face on no principal plane is recorded with its
inclination (`Input.inclined_levels`): within the draft limit, `plan` defers it as
`inclined plane` ("a plane inclined N° to the axis (a draft face)"); a steeper one is an
inclined plane like any other (below).
Pocket/recess floors and walls, slot walls, boss/pad tops and turned faces never become
heights on the ladder; their families' other quantities (corner radii, chamfers, fillets) remain
deferred. Every interior principal plane level that is not a height is a shoulder located from its
axis's origin at its exact plane station (Specify's general.rs plane levels): the recognised step
levels, the planes of the turned, pocket, slot, section-recess, channel and flat families, plate
thicknesses and through-step sections (whose own grammar stays deferred), and planes no family
claims. The exceptions are a plane on a bound of the part (the envelope states it), a hole step's
floor, a bore floor whose entry is located (its depth measures it), and a face accounting calls
Supporting (a boss's free-end cap).

A caller that locates some planes by its own callouts (for example the walls of a pocket, slot
or section recess) lists their faces in `Input::owned_elsewhere` (default empty; JSON without it
reads as empty). A shoulder is one plane with all its coplanar faces in the body, so **any**
listed face skips the whole shoulder: every face on that plane goes with it, including a coplanar
outer step face the caller did not list. The skipped shoulder's location, and the location of
each plane it covers, is reported as conveyed with no `by` and `why` "deferred: owned by the
caller's planner". With the list empty the plan is unchanged.

Pocket floor and cylindrical boss cap ownership includes consulted
constituent faces from the same recognition run, rather than just defining walls. Hole depths are stated from the surface the hole opens on (the face it is drilled from): a bore
depth includes the recesses outside it and the mouth chamfer or countersink outside those, a
counterbore-class step counts the steps and spotface outside it, and far steps count from the
far surface; `Size::start` (and `Hole::start`, `Required::start`) names those faces. A lip (a boss
coaxial with the hole, narrower than the step it stands in, its free end meeting the bore inside
that step, as LM10UU's ⌀11.2 rings in its ⌀16.4 counterbores) is a further step of the hole and no
longer a deferred boss: `lips.<i>.diameter` and `lips.<i>.depth`, its free end's depth from the
surface the hole opens on (`far_lips.<i>` from the far surface for one in a far step). Each step's
diameter names its own cylinders as its stage (`Size::stage`), as its depth does. The one
exception to depths from the surface is a threaded blind hole (a modelled thread, `Hole::thread`, or a hole the caller lists in
`Input::threaded`): its bore depth is `Hole::drill`, the bore's own length plus the mouth chamfer
at its opening, with no recess or countersink, which recognition publishes on every blind hole with
a counterbore, spotface, outer step or countersink (threaded blind holes keep their own drilling
depth; Draftwright, 25 Nov). Each depth also
publishes its stage (`Size::stage`, `Hole::stage` for the bore: the cylinder faces it measures)
and its two ends (`ends`: [from, to] `DepthEnd`s), each at its exact station along the hole axis
and anchored (`Anchor`) on the perpendicular planes bounding the stage there, else its circular
rim edges, else a point on the axis derived from the stage's cylinders (CAx-IF PMI RP §5.1.4),
the start too when no planar surface starts it;
the far end is the stage's real station nearest the nominal within the published 0.01 mm. A step whose wall meets its floor through a round or chamfer (a filleted counterbore floor) is measured to the floor plane past the round, not to the wall's end. Hole floors and bounded axial annular shoulders adjacent to recognised hole walls
belong to their hole size/depth (a hole floor's location is conveyed by the depths, near or far, that
end on it); larger entry/support faces remain step evidence.
A hole, pattern centre or plane containing the axis of a round outline (a cylinder filling the extent along
the location's direction) is located across that axis by the axis: its location from the tangent
is conveyed (`on the axis:`, empty `by`). Where both bounds of an axis are one cylinder's
tangents, the overall extent is that cylinder's diameter (a turned step's, else
`envelope:<faces>`), which conveys it. An interior plane none of these locates is deferred as `non-step plane`. A plane inclined to its nearest principal direction by at most
`Policy::draft_angle_max_deg` (5° by default; 0 turns this off) is a draft face: deferred as
`inclined plane` with its inclination, never a level or a location. `plan` applies the limit:
`Input` keeps every inclined plane with its inclination (`Inclined::inclination_deg`), so one
`Input` plans under any limit (machined 0°, moulded 5°) without recognising again. Planes on no
principal axis (`Input.inclined`, excluding chamfers, fillets, blends and holes' own faces; draft
faces are dropped at plan time) are grouped into lines of parallel normals, each sharing one exact canonical direction;
every other plane of a line is located along it from the line's origin (a datum plane on it,
else its lowest station; ids end in `/normal`). The origin plane itself, and a lone inclined
plane, is deferred as `inclined origin`: its angle and offset from the principal frame are not
planned. An unpatterned hole on no principal axis is
located from each principal origin and each inclined line origin whose normal is square to its
axis. Outer prismatic extents are required between real faces on both bounds. When an axis's origin is interior (a datum between the ends) and no location joins its
station to either end (a stated depth's span counts as a link), one location joins it to the
nearer end, so every station is reached
from the origin without closing a chain. A side
with no principal plane on its bound measures from the curved (or inclined) face(s) touching it,
at the tangent station (`Input.ends`, `plane: false`; on a cylinder `Support::tangent` gives the
tangent point, its face, the cylinder's axis and radius); only a side with no face on its bound gets
no location, conveyed as having no physical support (no location is anchored to the bounding
box). A zero-length location (under 0.005 mm, half the published 0.01 mm resolution) is conveyed as
`zero length`, never dropped silently; a plane that close to a bound is on the bound. A turned or stock envelope acquires no Cartesian box extents: it states its overall
extent only on an axis with a plane on a bound (its length; a stock's principal across-flats), and
across an axis whose two bounds are curved its outer diameter, which the turned step on that
cylinder states, or else the envelope cylinder (`envelope:<faces>` in `sizes`). Only an axis with
neither keeps its `deferred:envelope:<axis>` claim. An
unknown hole bottom states no depth, a depth conveys a plane location over its own span, and a
boss cap no manufacturing record claims gets no shoulder location.

Consumers with existing recognition can build `Input` directly, using the same
contract: unique face-derived feature ids, sorted face sets, finite coordinates,
positive sizes, valid axes `0..3`, normalized drilling directions and canonical
size-role names. When known, `Plane.body` and `Support.body` must agree. Do not substitute
recognition ordinals for identity. `Hole.depth` is blind depth; `traversal` is a
through segment's material length, used only to count drilling across narrow slits.
`Hole.bottom` reuses recognition’s typed `Bottom` enum. `Hole.carriers` is the faces its sizes and locations are carried on:
its support's faces without a planar floor (empty when it has none); location supports of holes,
pitch witnesses and pattern group supports use them, while the id and depths keep the floor.
`specified` contains the file's already stated requirements, with its tolerance
classes and ids; the adapter does not read or reinterpret semantic PMI itself. `contracts` holds
location contracts (member holes, a `Tolerance`, datum labels): the plan locates each contract's
members by their own hole grammar from the datums it names (only locations from them, pitches
and a bolt circle's diameter; a contract naming no datums governs only its pitches and bolt circle
diameter, as Specify's contracts did), with the
contract's tolerance, as specified requirements `contract:<generated id>` added before any
coincident consolidation. A generated location of contracted members along a line the contract
locates them on is conveyed by the contract's claims. `positioned` lists features a position
tolerance controls (Specify's `retain_unpositioned_targets`): after consolidation, a General
location (not a pitch) to a hole or pattern that also covers unpositioned features keeps only
those in its covers, its target moved to an unpositioned member on the same station (1e-4) when it
named a positioned one; where no unpositioned member shares the station the row is kept as it is,
for the consumer's rule on a wholly positioned measurement.

## Output and PMI

`plan(&Input) -> (Vec<Required>, Vec<Conveyed>)` returns sorted, deterministic values.
`Required` has an id, `Kind::Size { feature, role, kind }` or
`Kind::Location { from, to, direction }` (a unit normal; `Kind::axis()` names a principal
one, and older JSON's integer `axis` reads as its direction), nominal, count, optional `PatternRole`, tolerance,
optional reference carrying ids, and all covered feature ids. Separate bore, blind
depth, counterbore, spotface, outer-step and countersink quantities are separate size
requirements. A mouth chamfer (a cone at the hole's opening below the countersink ratio, 1.5)
is `mouth_chamfer.size` (radial, mm) and `mouth_chamfer.angle` (degrees, to the surface the
hole opens on), or `far_mouth_chamfer.*` at a through hole's far end; like every hole detail it
is part of the hole's specification, so holes differing only by it are not one pattern. A drawing may combine these into one callout; a callout count and an
atomic requirement count are therefore different measurements.

`Support` retains feature id, face set, body, point and whether it is a physical
plane rather than a point/axis. Requirement ids derive from faces and semantic
roles; group ids derive from sorted member ids. Actual patterns use `pattern[...]`;
counted unpatterned sizes use `multiple[...]` (MultipleElements). Pitch endpoints
are actual member-hole supports, with that member's stable id and faces. On a grid,
the lexical first member at the first station and the lexical first member aligned with it
(on its row) at the second witness the pitch; other rows are
covered by the pattern membership and interval count. First-member line locations
also name the actual first hole. They are stable under recognition
list permutations, not across arbitrary renumbering of the source B-rep. Use
quiddity correspondence to transport ids across changed topology. Characteristic
numbers can attach to these ids. `Conveyed` explicitly maps retired member or
coincident requirements to surviving ids with a reason. Its `by` is flattened;
consumers need not follow chains of omitted ids. Explicit deferrals are also returned
as `Conveyed` with an empty `by` and `why = "deferred: owned by <family> (later slice)"`
(or `"deferred: <reason>"` when the deferral carries one, e.g. an inclined plane);
these records promise no surviving requirement. An empty `by` means either such a
deferral or a quantity that is not established: a depth whose bottom is unknown
(`why` starts `bottom is unknown`; not reported when a `specified` depth of that hole states it), a location with no physical support (`why` starts
`no physical support`), or a zero-length location, whose target lies on its origin's station
(`why` starts `zero length`), or a hole on a round outline's axis (`why` starts `on the axis:`). A zero-length station walk cannot convey a requirement, and a member
location without a nonempty pattern proof stays required. Their typed metadata is in
`input.deferred`. `covers` retains displaced claims.

`coincident(&input, &required)` reports, for each non-pitch location, the features it covers
that lie at its target's station along its direction (within 1e-4, same body): covered hole,
plane, step-height, feature-size and location-end supports, and a pattern origin (from
`pattern_origins`) in place of its members when the location covers them all. A location whose
only such feature is its own target has no entry. Pass the requirements as they will be lowered:
their ends are among the supports. `Input::location_direction(&from, &to)` gives the direction a
stated location measures along by the rule `plan` uses: the normal of the principal (`planes`,
`ends`, step heights) or inclined plane it measures from, else to; between holes or pattern
centres, the single principal axis their offset spans once the (common, principal) hole axis is
removed. Between two such parallel axes whose offset spans two principal axes, it gives that
offset itself, from `from` toward `to`, square to both axes: the direction a centre distance is
measured along (`haecceity::measure::between`); `plan` never states such a location itself. It
returns `None` when the offset is zero, or spans two axes without an axis at each end, or the
axes differ: it never snaps to the larger offset, so the caller reports such a location rather
than guessing.

`Required::dimension_kind(resolve)` returns haecceity's `pmi::DimensionKind` using a
consumer-supplied feature-arena resolver. Planner string ids never pretend to be
PMI arena indices. For coincident claims, the resolver can allocate a per-requirement
group from `covers`; the helper maps the kind but does not populate or validate the
consumer’s feature arena. `Pattern::pmi_feature(resolve)` returns
`Feature::Group { kind: PatternOfFeatures, members }`. For counted unpatterned
sizes, consumers can build a `MultipleElements` group from `covers`. Support face
sets can be lowered to `Feature::Items` with `Anchor::Face`. Angles lower as angular
sizes with Equal selection; the nominal remains in degrees.

`located(part, &Recognition, &PartPmi)` (with the `presentation` feature) reports where the
file's own PMI already locates the recognised holes (`hole:<faces>` ids), direction by direction,
in file coordinates: a location dimension locates the holes on its located side (its `to`, or its
`from` when only that side has holes) and every other hole whose axis lies on the same line across
the direction, measured along the direction haecceity's `presentation::linear` resolves from the
dimension's own geometry; an angular or unresolved one locates in every direction (`None`); a
datum on a hole locates it across its axis where no other datum plane measures. Which of these a
drawing rule (D8) needs is the consumer's choice.

## Rules and provenance

Adapted from pzfreo/draftwright `origin/main` **1c830977** (same copyright owner):

- `dims/holes.rs`: patterns before single holes; full evenly spaced principal-axis
  lattices use their centre and one pitch per varying axis. Lines use their first
  member and counted intervals. Irregular/rotated lattices fall back to individual
  locations. Complete identical machining specs share counted sizes. Signed drilling
  directions, blind depths and every enlargement remain spec constraints.
- `bridge/holes.rs::established_with`: at least two identical members; reject missing,
  repeated, oblique or coaxial members. Five holes establish a bolt circle; smaller
  circles need a parallel hole/boss axis within 0.5 mm of the centre. Circle diameter
  and centre state the pattern. Through traversal lengths do not split identical
  requirements. Plain coaxial through segments separated by less than one bore
  diameter count one drilling; wide gaps, blind or enlarged bores remain separate.
- `dims/pmi_policy.rs::{origins,selected_origins}`: Automatic uses the first usable
  datum ordered by label then face set per axis. With no usable datum on an axis, the origin
  is a flat end: the principal plane on the minimum bound if there is one; else the principal
  plane on the maximum bound (a turned part with a curved minimum end and a flat maximum end
  measures from the flat end, as a drawing would); else, with neither end flat, the minimum
  end as before (its curved face(s) at the tangent station, or the faceless placeholder when
  no face touches it). Policy Minimum/Maximum use that end (plane, else curved face at the
  tangent) regardless of flatness; Datum overrides it. A missing or unusable datum (Automatic
  or a named Datum) falls back to the same flat-end choice as no datum. A datum given by a plane (`Datum::plane`, e.g. one set by datum targets with no
  face on its plane) is usable on the axis of its normal (principal within the planner's
  1e-6 tolerance), else as the origin of the inclined line parallel to it (not deferred as
  `inclined origin`); its plane wins over its faces. Its origin is a synthetic support with
  feature id `datum:<label>` (no recognised feature uses that prefix, so location ids
  `dim:datum:<label>/to/<to>/<axis>` are stable and never collide), `at` the plane's point,
  `plane: true`, `body` the faces' solid when they share one, and `faces` the datum's own
  (sorted) faces, which need not lie on the plane:
  a consumer reads the `datum:` prefix as "the origin is the datum plane at `at`, not a face".
  `Input::from_recognition` takes the plane in part coordinates and measures it in the
  planning frame. The same origin selector applies to holes, step heights and shoulders
  on every axis. Maximum origins traverse a counted height ladder downwards;
  interior origins use individual baseline heights. Zero distance creates no dimension.
- `dims/levels.rs::{ownership,project,repeat}` and `dims/steps.rs` ownership boundary:
  one height ladder, base to each unowned level, plus riser shoulders located from
  the part box. Vertical risers must have their foot on a retained body level; ramps
  need both ends on retained levels or the envelope. Equal shoulder stations merge
  to the thousandth. Three or more uniform rises (within 10% of their mean) share
  one counted rise, including the rise to the top when it matches. Multi-axis plate
  base tops belong to plate thicknesses. Through-step ownership is resolved to a
  fixed point against levels, shoulders, plates and extents: sections that need
  their own leg grammar own their corner levels (where both ends of the section
  are on the solid) and box-ended shoulder sites and are explicitly deferred. A
  recognised turned profile has no prismatic ladder.
  Plate thickness and independent through-step section requirements are later-slice
  feature owners, not anonymous baseline intervals.
- `dims/holes.rs::{merge,consolidate}` and `dims/redundancy.rs`: coincident raw spans
  merge only with equal tolerance contracts, count and pitch intervals, within
  0.0001 mm, independently of views or labels. General, Basic, Untoleranced and
  exact Explicit contracts are distinct between generated claims. A specified
  requirement replaces the generated equivalent for the same feature and physical
  span **regardless of tolerance**, with an explicit conveyance reason; a counted
  size must still cover the same members and count. Equivalent locations can have
  reversed endpoints, and a plain authored location can replace a generated
  first-member location. Remaining coincident claims prefer specified then lexical
  id; all covered claims survive. Pitch and non-pitch never merge. Different bodies
  never merge coincident supports; on a part with one solid, a face on no body (a face of the
  file's surface model) agrees with the solid's, and a coincident claim to the solid's face owns
  one to such a face. The match is by station alone: a separate surface that happens to be
  coplanar with a solid face (e.g. a displaced copy of the shell) is taken as located with it.
- `lint/redundancy.rs::path`: a bounded breadth-first station walk detects closed
  physical-plane chains per axis, body and tolerance contract. Its edges also include every
  stated (`specified`) plane location, whatever its tolerance, and each surviving straight depth's
  span between its entry and floor plane stations along its drilling axis, principal or an
  inclined line's normal (Specify's `station_path`), so a floor located
  from the origin that the entry's location and the depth determine is conveyed; a generated depth
  whose entry and floor a chain of stated locations joins is conveyed by them (a reference with
  `policy.references` when untoleranced). A generated plane location whose stations a chain of
  stated locations joins is conveyed by them; a chain the origin does not reach gets one
  generated connection, to the nearest of its stations no stated location locates (D8: never a
  second location in a direction), and the others are conveyed through it. A stated location
  along a principal axis or an inclined normal in the other sign takes the planner's direction
  for this. Point locations and
  pitches alone never supply plane edges; a survivor carrying a merged plane claim
  retains that interval’s graph ownership. Already specified requirements are authoritative;
  generated determined intervals are conveyed by the existing path. With
  `policy.references`, untoleranced determined intervals remain as references.
  Toleranced requirements never become references. Counted step repeats retain
  their overall height: Draftwright lint's `level_span` recognizes only
  `step_height.length.h...`, deliberately excluding the aggregate
  `step_height.length` repeat from its station graph. We follow that boundary and
  do not expand an approximate mean rise into exact virtual plane stations. Unrelated equal values do not
  determine one another. Layout and optional sheet references play no role.

Defaults request general tolerance, automatic origins, no references and a 5° draft angle. There is
no precision/label key: any stated precision that must prevent merging belongs in
`Tolerance::Explicit`. Inputs and recognition are never mutated.

## Tests and comparison

The module tests re-express Draftwright requirement assertions from `dims/holes.rs`
(raw ends, tolerance separation, specified priority, id tie-break), `bridge/holes.rs`
(principal axes, identical/blind/through specs, pattern acceptance and small-circle
corroboration, slit drilling counts), `dimension_rules` (grid, blind/through,
counterbore/spotface/countersink quantities, determinism), `repeated_dimensions`
(shared parallel-row pitch, distinct pitch stations, location/level ownership),
`ownership_rules` (one statement per span, toleranced dimensions never reference),
`coverage_holes` (each accepted shoulder station), and `h5_chains`/`lint/redundancy` (physical
station paths, closed chains and optional references). Additional tests exercise
PMI lowering, body isolation, the real recognition adapter, pocket-floor and turned-envelope deferral, counted step ladders and conveyed-id validity.

Skipped deliberately: holes' oblique-view ordering/rim tips and slot/boss precedence;
bridge JSON field parsing (typed input), boss-frame parsing and rendering checks;
all three `dims/recesses.rs` tests (pocket maximum depth, edge-open pocket location,
pocket-on-box location); lint's turned-chamfer/whole-boss plane test; h5 turned
ladders, boss/slot ownership and editor omissions; repeated slot widths/boss heights;
coverage's double-D, independent seat, profile-angle and ink assertions; all view,
placement, text, precision, rendering and editor-policy assertions in the named suites.
Slots, recesses, bosses, turned ladders and dimension schemes remain later slices.

`tools/compare_dimensioning.py` runs the example and `draftwright plan` sequentially
on a plate and all entries in Draftwright's `tools/quality_parts.txt`. It emits a
JSON-lines report outside the repository: total required quantities, Draftwright
hole/level/envelope statements and expanded quantities, plus **every** unmatched
quantity and its source id. It includes unplaced wants, restores wants conveyed
by hole tables from their `covered` records, and expands compound callouts. Axis matching maps the inferred frame back onto file axes; a reversed
origin can still produce complementary offsets. Use the original plate (its SHA is
in the issue's recorded binding), not Specify's annotated output, which selects
Draftwright's authored-PMI policy. Build the read-only Draftwright source into a scratch target directory and record its revision/version with comparison results. Reports are not snapshot goldens.
