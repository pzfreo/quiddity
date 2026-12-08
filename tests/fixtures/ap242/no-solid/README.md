# Semantic PMI with no solid (#457)

| File | What |
|---|---|
| `pmi_no_solid.stp` | AP242 edition 1, written by hand. One part, `block`, whose shape representation holds only an `axis2_placement_3d`: no solid, shell or face. Semantic PMI on shape aspects that name no geometry: a diameter, nominal 10 mm, +0.05/-0.1, on "bore"; a linear distance, nominal 50 mm, from "left end" to "bore axis"; datum A on a datum feature; a perpendicularity of 0.02 mm of "bore" to datum system A. |
| `pmi_no_solid_control.step.gz` | The same PMI on a real solid, from `tools/make_pmi_no_solid_control.py`: an 80 x 40 x 20 block with a d10 through bore along z at x = 50, y = 20. "bore" names the bore's cylindrical face, "left end" and datum A's feature the plane face at x = 0, and "bore axis" is a `derived_shape_aspect` from "bore". Compressed with `gzip.compress(..., compresslevel=9, mtime=0)`. |

Both pass `quiddity validate` (AP242 edition 1 schema and rules). `pmi_no_solid.stp`'s shape
representation first had no items, which the schema refuses (`representation.items` is
`SET [1:?]`); the placement is its one item.

`tests/pmi_cli.rs` (`pmi_without_a_solid_is_read_without_geometry_and_its_control_reads`) pins
the behaviour: `pmi read` reads the first file's PMI with no geometry (every feature names no
item; a `fact` finding says so), `pmi check` accepts what it reads, and a geometry command
refuses the file (`StepError::Incomplete`), naming the 4 PMI items `pmi read` can read. The
control's PMI is read on its faces.
