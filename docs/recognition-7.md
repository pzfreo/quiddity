# Recognition 7: shared freeform continuity groups (#736)

`quiddity-rust/recognition/7` keeps the [version 6 contract](recognition-6.md)
except for the representation of freeform continuity. A `freeform_surfaces`
record now has an integer `continuity_group_id` in place of its inline
`continuity_group` array. Its `continuity_links` still name direct neighbours
and distinguish `same_support` from `G1`.

The table belongs to the document, alongside `hole_sets`. Both the top-level
family and the document's record parameters refer to that one table. Groups
make no feature or face claims. An abbreviated result for two linked faces
looks like this.

```json
{
  "freeform_surfaces": [
    {"face": 3, "continuity_group_id": 3},
    {"face": 8, "continuity_group_id": 3}
  ],
  "document": {
    "schema_version": "quiddity-rust/recognition/7",
    "continuity_groups": [{"id": 3, "faces": [3, 8]}],
    "records": [
      {"family": "freeform_surfaces", "parameters": {"face": 3, "continuity_group_id": 3}},
      {"family": "freeform_surfaces", "parameters": {"face": 8, "continuity_group_id": 3}}
    ]
  }
}
```

Each group is one connected component of the native freeform links, including
the starting face. Face indices are unique and ascending. The smallest index
is the id, so an isolated face names itself. Look up groups by id, which
can be sparse. The table lists referenced groups in ascending id order and
is omitted when empty. A more specific feature can suppress a freeform
record after discovery. As in version 6, the original component and its links
retain that face. Ids are local to the part's face numbering.

[Evidence/2](evidence.md) has its own `continuity_groups` at the root.
Resolve `features[].record.continuity_group_id` there, including in the
evidence half of a combined analysis.

## Body keys

Use `body_key` only as an identifier for matching bodies. Recognition can
keep the key even when the kernel refuses to measure the solid. In a framed
key `{origin, axes, bounds, volume, area}`, **`volume` and `area` are matching
values**. They can be wrong when mass is refused. The same applies to the
last two entries of an unconverted key. Never use them as measurements. This
holds whatever the mass is refused for: overlapping holes, or a face or shell
whose measurement is not believed. A better measurement changes a key, so keys
match only within one version of quiddity.

For solid index `i` (starting at zero), use the public measurement for your
interface. Volume is in mm³ and surface area is in mm².

| Interface | Measurement | On refusal |
| --- | --- | --- |
| [CLI](brep-writer.md) | `solid_volumes[i]` in the `quiddity brep` report | The entry is `null` |
| [Rust](rust-api.md) | `part.solid_mass(i)` on the original part returns `Some((volume, area))` | `None` |
| [Python](python.md) | Read `result["volume"]` from `result = quiddity.solid_inertia(step, solid=i)` if available | The entire result is `None` |

The Python volume uses the centroid as its reference, as does
`solid_inertia_volumes[i]` in the CLI report with `--inertia`. These can
differ from `solid_volumes[i]` on shells with small gaps.

## Spline faces read differently by haecceity and recognition

The version 6 document has two notes on this under
[Unmeasured faces](recognition-6.md#unmeasured-faces-for-303). They are new in 0.7.4 and apply to
recognition/7: how the frame is placed over a face with a very narrow knot span (#862), and
which answers use the corrected reading of a spline face that closes in one parameter (#858) until
0.7.5.

## Reading saved results

In recognition/6 and evidence/1, read `continuity_group` directly. In Rust,
`RecognitionDocument::continuity_group(record)` resolves either layout.
On typed Rust `FreeformSurface` records, only the first retained face of
each group stores the member vector. Every record carries the id.

`correspond` reads the enclosing result's fingerprints and skips the
recognition document. [Fingerprint/6](correspondence.md#fingerprints)
makes older versions refuse this result. Fingerprint values are unchanged
and stored /4 and /5 fingerprints remain readable.
