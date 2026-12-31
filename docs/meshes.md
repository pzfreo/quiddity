# Features from a triangle mesh

An STL file, or a STEP file written from one, has a flat face for every triangle and no holes to
find. `quiddity::mesh` turns a clean mesh into a part with planes, cylinders and cones first, and
recognises that. It is part of the Rust library; the command line and the Python package don't have
it yet.

```rust
let read = quiddity::mesh::recognise_stl_bytes(&std::fs::read("plate.stl")?)?;
for warning in &read.warnings {
    eprintln!("{warning}");
}
for record in &read.document.records {
    println!("{} {:?}", record.family, record.evidence_status);
}
```

| You have | Call |
|---|---|
| STL bytes, binary or ASCII, in millimetres | `recognise_stl_bytes` |
| triangles with their corners counter-clockwise from outside | `recognise_triangles` |
| a `Part` read from STEP, with mesh solids in it | `recognise_faceted_part` |

Each has a variant that takes `RecognitionOptions`. The conversion without recognition is in
`haecceity::mesh_surfaces`.

**Only on request.** `correspondence::recognise`, the evidence, the dimension plan and the command line read
a part as it is, also one made of triangles.

**Face numbers.** The records number the faces of the converted part, `read.conversion.part`, not the
triangles or the faces you passed in. `read.conversion.sources[face]` lists those that a face came
from.

**Sizes are estimated.** A record on a converted face has the status `estimated_from_mesh` instead of
`verified`, and the document says `"mesh_estimated": true`. A round face gets the radius through the
corners of its facets, which most programs put on the true surface.

**Several solids.** Each mesh solid of a part is converted by itself, and exact ones are kept as they
are, with their own status; for exact measurements of them use the part you passed in. A mesh solid that can't be converted is left out, with a warning and its
number in `read.conversion.left_out`.

**What isn't converted:** balls, tori and freeform surfaces, cones that meet a flat at less than 35
degrees (such as a 120 degree countersink), drafts under 3 degrees, many cones with a flat, slot
or hole across them, open or damaged meshes, and noisy
ones such as scans. The warning says why, and no features are reported for that solid. Neither are
they where the converted solid doesn't have the volume the mesh leads to.

**Coarse meshes.** A bar with twelve flat sides and a round one meshed with twelve facets are the same
triangles. Up to eighteen facets to the turn, or five in all, are read as round with a warning. Up to
three flats side by side stay flat, unless they are even and more than 19.5 degrees wide, as a
coarsely meshed quarter round is. A flat on a shaft stays one if it is more than about twice as wide
as the facets beside it; a narrower one can vanish without a warning, such as one 0.15 mm deep on a
20 mm shaft of 36 facets. Six or more even flats at shallow angles are read as round without a
warning. The finer the mesh, the smaller what can be missed.
