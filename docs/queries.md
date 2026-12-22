# Datum candidates, mates and picked measurements

Facts a caller (Specify, Draftwright) asks of a part or an assembly and words or chooses from
itself. Quiddity finds and reports them; which datum is A, what a mate means and how a refusal
is worded stay with the caller. Moved from specify-core 9963b6df (`rules/datums.rs`,
`mates.rs`, `extras.rs`) so the two projects cannot disagree on the geometry.

All three read exact geometry: a plane's normal and a point of it, a cylinder's axis line and
radius, never centroids or rounded keys. They share one set of tolerances,
`haecceity::measure::{LEVEL, PARALLEL, RADIUS}` (1e-4 mm between levels or axis lines, 1e-6 on
direction cosines, 1e-6 mm between radii).

## `haecceity::measure::between`

`between(part, from, to) -> Result<Measurement, MeasureRefusal>`: the distance from coplanar flat
faces `from` to `to`, which are either parallel flat faces at one level (`Target::Plane`) or the
cylindrical faces of one axis running along the reference (`Target::Axis`, a hole's or boss's
axis). Both levels are read along the first reference face's outward normal (`direction`,
`from_level`, `to_level`, `distance`). Each failed check is a named `MeasureRefusal`
(`NoReference`, `NoTarget`, `NoSuchFace`, `ReferenceNotFlat`, `MeasuredFromItself`,
`ReferenceNotParallel`, `ReferenceNotOneLevel`, `TargetNotParallel`, `TargetNotOneLevel`,
`TargetNotOneAxis`, `AxisAcrossReference`, `TargetMixed`, `SameLevel`), checked in that order;
the caller maps them to its own messages. The module also exposes the plane and axis tests the
datum candidates group with: `plane`, `axis`, `parallel`, `perpendicular`, `coplanar`,
`same_axis`, `coaxial`.

`between_values(from, to)` is the same measurement on stored values, for a caller that has the
faces' geometry but not the part (Specify's rules, browser engine and MCP): `from` is
`&[(usize, Option<Plane>)]` and `to` is `&[(usize, Option<Plane>, Option<Axis>)]`, each face's
index with its `plane(part, face)` and `axis(part, face)` (`None` where the face has none).
From flat faces, `between` builds these values and calls it, so the two give the same result,
refusals and order included; `NoSuchFace` is the one refusal only `between` gives. `Plane { normal, point }`
and `Axis { point, direction, radius }` (`Plane::new`, `Axis::new`) serialize and deserialize
under haecceity's `json` feature, so they can be stored in an analysis and read back.

From an axis: when the `from` faces are not all flat but are all cylindrical, `between` measures
from their one axis to the parallel axis of the cylinders `to` (`Target::Axis`, a centre distance
between two holes, bosses or bores) through `between_axis_values(from, to)`, where `from` is
`&[(usize, Option<Axis>)]` and `to` is as above. `distance` is the perpendicular distance between
the two lines, `direction` the unit vector square to the reference axis from its line toward the
target's, and `from_level`/`to_level` the lines' positions along it. Its checks, in order:
`NoReference`, `NoTarget`, `ReferenceNotOneAxis` (a reference face with no axis), `ReferenceNotFlat`
on the first reference face (a target face with no axis: distances to flat faces run from flat
faces, as before), `MeasuredFromItself`, `ReferenceNotOneAxis` (reference cylinders not on one
line), `TargetNotOneAxis`, `AxisNotParallel`, `SameAxis`. A reference mixing flat and cylindrical
faces is refused `ReferenceNotFlat`, as before; `between_values` is unchanged (#572).

## `quiddity::datums`

`candidates(part, &recognition) -> DatumCandidates { turned, axes, planes }` reports every
candidate; nothing is filtered out by policy.

- `axes`: every `AxisGroup` (the coaxial cylinders of one diameter: `faces`, `diameter`, total
  `area`, `origin` the axis point nearest the origin, `direction` with its largest component
  positive), largest total area first. Two areas within max(1e-6 mm², 1e-6 of the larger) of
  each other are equal; equal areas put the larger diameter, then the lower first face, first.
- `turned`: present when the part is turned: the recognised turned steps (else a turned body's
  external cylinders, else bosses) share one axis and their area exceeds that of the planes not
  square to it (Specify's dominance test). `Turned { origin, direction, seats }`, `seats` being
  the indexes into `axes` of every group holding a recognised turned cylinder, so largest first.
  Which seat is datum A (Specify skips threads and knurls) is the caller's.
- `planes`: every `PlaneGroup`, the flat faces of one body facing the same way at one level
  (`faces`, `face_areas`, `normal` outward, `offset` along it, total `area`), largest total area
  first (areas equal as for `axes`). Groups are per body, a deliberate change from Specify's
  `coplanar_ids`, which grouped coplanar faces of different solids together.
  A proven hole overlap leaves the face in its group and preserves the ranking.
  Its entry in `face_areas` and the group's total `area` are `null` in JSON
  (NaN in Rust). Other members keep their measured areas.
  - `recess_faces`: the planes of slots, channels, pockets, section recesses (with their
    constituent faces) and holes; a slot's or channel's closed end walls (on its end plane,
    facing back into it); and a flat blind hole's bottom. `recess` is true when every face is
    one.
  - `at_open_end`: faces on a slot's or channel's end plane that face away from it, the faces it
    opens through (a through channel's ends are the block's outer faces). Not recesses; reported
    for a caller that treats any face on a slot's end plane as a poor axial stop, as Specify does.

  End planes and hole bottoms are found from exact geometry: where the record's own faces (a
  hole's cylinders) end, along the candidate plane's normal, within `LEVEL`. The records'
  published levels (`lo`/`hi`, `depth`, rounded to 0.01 mm) are never used for this.

Which group is datum A, B or C, the assembly contact preference and the "nearly as large"
doubt stay with the caller; `face_areas` lets it choose by the largest single face, as Specify
does.

`coplanar_faces(part, face)`: every flat face of the same body as `face` facing the same way at
its level, connected to it or not, `face` included (a coplanar pick); a face that is not a plane
is alone.

## `quiddity::mates`

Each part is given with the placements of its instances (`&[(&Part, &[Placement])]`); every pair
of instances is compared once, a part's own instances with each other too, and `a` is the
earlier instance. Faces are named by `FaceRef { part, instance, face }`.

- `cylinder_mates(parts) -> Vec<CylinderMate { a, b, bore_a, bore_b, diameters }>`: cylindrical
  faces on one axis (within `REACH`, 0.01 mm) whose spans along it overlap or touch, whatever
  their diameters. Bore or shaft is quiddity's cylinder evidence (`external`), so recovered
  freeform cylinders take part too.
- `planar_contacts(parts) -> (Vec<Contact { a, b, area }>, Vec<Refusal { a, b, reason }>)`: flat
  faces facing each other in one plane (within `REACH`) whose common area
  (`haecceity::overlap::common_area_placed`) exceeds `LEAST_AREA` (1e-3 mm²); the area is exact,
  not rounded. A facing pair whose area could not be measured is a `Refusal` with the kernel's
  reason.

What a mate means (tapped, clearance, H7/h6), "a face whose mates disagree gets none", and which
contact a part rests on (the most contact area on one plane) stay with the caller; the
contacts give it each face's contact areas.

## `quiddity::placement`

`placements(part, &recognition) -> Vec<Placement>`: one per record of the recognition
document (refusals left out), in document order, keyed by its document ID (`record`, such as
`holes/3`). Where a feature is is reported; how it is worded (`on the −Z side`, `in the Ø70 boss
around the Ø45 hole`, `round the Ø10 boss`) and what it is measured from (a hole's axis, a
corner) stay with the caller. Moved from specify-core `src/revision.rs` (`along`, `locate`),
whose record-position tests (an axis snapped at 0.999, a record's ends within 1 mm of the box,
0.01 mm and radius + 0.5 mm circle tests) it replaces with exact geometry at haecceity's
tolerances.

- `axis`: the one axis line (`Line { origin, direction }`, origin nearest the origin, direction
  largest component positive, exactly ±X/Y/Z when parallel to one, no negative zeros) of the
  record's analytic cylinders, whatever their diameters; `None` without cylinders or with
  several lines (a pattern: read its first member's, `Record::members`). A straight fillet or
  blend is a cylinder too, so it gets `axis`, `part_axis`, `opens_on` and `coaxial_with` from
  it. A record that is not a pattern (no `members`, not a `*_patterns` family) and has no
  cylinder face (a notch, channel, slot, groove, step, rib) takes the axis it publishes: its
  `axis` (a letter or three numbers), else `long_axis`, `axis_direction` or `direction`,
  snapped the same way. That direction gives `part_axis`; it is an `axis` line only where the
  record also publishes a point on it (`axis_point`, `axis_origin`). `opens_on`, `hosts` and
  `coaxial_with` still come from cylinders only. `part_axis`: `0`/`1`/`2` when the record's
  axis is parallel to X/Y/Z (`measure::parallel`).
- `opens_on`: the ways along the axis (unit vectors, positive first, exactly ±X/Y/Z when
  parallel to one) in which the record's faces, with the faces its proof consulted
  (`constituent_faces`: a mouth chamfer, a boss's free end), reach the extreme of the record's
  own solid within `LEVEL`: in an assembly each solid is its own part. `through`: both ways. A
  hole through a web thinner than the solid reaches one side only; its record's `bottom: "through"` says it is through. A
  boss that stands on an inner face reaches neither; which way it stands is its record's
  `axis`.
- `hosts`: the bosses the record lies in, smallest first: bosses of the same solid on a parallel
  axis whose cylinder holds the record's largest cylinder (smaller, and within it, by `LEVEL`)
  and whose span along the axis overlaps the record's. A coaxial hole beyond the boss's end is
  not in it.
- `coaxial_with`: the other records of the same solid on the same axis line
  (`measure::same_axis`): the bore
  through a host boss is the host's `coaxial_with` hole.
- `rounds`: for a fillet or blend, the bosses whose cylindrical face shares an edge with one of
  its faces, smallest first.

Which host is named, which coaxial hole is "the bore", which larger nearby hole a feature is
measured from and the corner fallback are the caller's choices.
