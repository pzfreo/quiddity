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

## Reading saved results

In recognition/6 and evidence/1, read `continuity_group` directly. In Rust,
`RecognitionDocument::continuity_group(record)` resolves either layout.
On typed Rust `FreeformSurface` records, only the first retained face of
each group stores the member vector. Every record carries the id.

`correspond` reads the enclosing result's fingerprints and skips the
recognition document. [Fingerprint/6](correspondence.md#fingerprints)
makes older versions refuse this result. Fingerprint values are unchanged
and stored /4 and /5 fingerprints remain readable.
