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

## `quiddity::datums`

`candidates(part, &recognition, exclude) -> DatumCandidates { turned_axis, axes, planes }`:

- `axes`: every `AxisGroup` (the coaxial cylinders of one diameter: `faces`, `diameter`, total
  `area`, `origin` the axis point nearest the origin, `direction` with its largest component
  positive), largest total area first; equal areas (within 1e-6 of the larger) put the larger
  diameter, then the lower first face, first.
- `turned_axis`: when the part is turned, the axis group to take the principal axis from. The
  recognised turned steps (else a turned body's external cylinders, else bosses) must share one
  axis and their area exceed that of the planes not square to it; then the largest seat among
  them that `exclude` leaves, as its whole group. `None` otherwise.
- `planes`: every `PlaneGroup`, the flat faces of one body facing the same way at one level
  (`faces`, `face_areas`, `normal` outward, `offset` along it, total `area`), largest total area
  first. `recess_faces` are the faces that belong to a recess: the planes of slots, channels,
  pockets, section recesses (with their constituent faces) and holes, the planes at a slot's or
  channel's ends, and a flat blind hole's bottom; `recess` is true when every face is one.

`exclude` holds faces never to offer (Specify passes its threads and knurls): an axis group with
one is left out, and excluded flat faces leave their groups; the turned-part test still counts
them. Which group is datum A, B or C, the assembly contact preference and the "nearly as large"
doubt stay with the caller; `face_areas` lets it choose by the largest single face, as Specify
does.

`coplanar_region(part, face)`: every flat face of the same body as `face` facing the same way at
its level, connected to it or not (a coplanar pick); a face that is not a plane is alone.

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
