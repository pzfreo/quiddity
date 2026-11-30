# Specify's test parts

Parts specify-core's tests read, copied so quiddity's own tests can hold the facts Specify
chooses from to Specify's expectations. Earlier files are described where their tests use them
(`tests/internal/planner_parity.rs`).

| File | Source | Read by |
| --- | --- | --- |
| `slotted_block.step.gz` | specify-core 9963b6df `tests/fixtures/parts/default_datum_a_takes_every_coplanar_face.step` (sha256 `b0bf8692…d9b8` before gzip) | `tests/datums.rs` |
| `GRM-03_thumbwheel_drive_screw.step.gz` | corpus 3ef0659 `gramel/GRM-03_thumbwheel_drive_screw.step` (Apache-2.0, the author's own; sha256 `b4d45581…d6b8` before gzip), the part specify-core's `tests/turned_defaults.rs` reads | `tests/datums.rs` |
| `GRM-05_depth_lock_bolt.step.gz` | corpus 3ef0659 `gramel/GRM-05_depth_lock_bolt.step` (as above; sha256 `73c7ee3e…3892` before gzip) | `tests/datums.rs` |
| `plate.step.gz` | specify-core `tests/fixtures/parts/plate.step` | also `crates/haecceity/tests/measure.rs` |
| `bearing-lm10uu.step.gz` | specify-core 25d70292 `tests/fixtures/freecad/bearing-lm10uu.step.gz`, byte-identical: the unmodified LM10UU by Francisco from FreeCAD-library f5ca01c `Mechanical Parts/Bearings/linear_bearings/LM10uu.step`, licensed under CC-BY-3.0 (https://creativecommons.org/licenses/by/3.0/); sha256 `e37e54ea…f536d` before gzip | `src/dimensioning/tests.rs` |

`../stack.step` is specify-core's `tests/fixtures/parts/stack.step` (byte-identical at 9963b6df),
read by `tests/mates.rs` as well as haecceity's overlap tests.
