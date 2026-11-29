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
