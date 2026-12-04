# Schema validation

`quiddity validate <file.step>` (Python: `quiddity.validate(step)`) checks a STEP file's
DATA instances against the AP242 EXPRESS schema with the same checks haecceity runs on the
files it writes, and prints the violations as JSON. It is **not a full EXPRESS conformance
checker**: it checks instance structure and types, plus a fixed, hand-transcribed set of
rules. A file it reports as `valid` can still break rules it does not evaluate.

```sh
quiddity validate part.step        # .step, .stp, or gzipped (.gz)
```

```json
{
  "format": "quiddity-validate",
  "version": 1,
  "file_schema": "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 7 1 4 }",
  "checked_against": "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 7 1 4 }",
  "note": null,
  "valid": false,
  "violations": [
    {
      "id": 300,
      "entity": "thread",
      "kind": "rule",
      "attribute": null,
      "rule": "thread.WR1",
      "detail": "0 of its property definitions [] have exactly one shape_representation_with_parameters of 8 to 11 items; exactly 1 required"
    },
    {
      "id": 830,
      "entity": "perpendicularity_tolerance",
      "kind": "reference",
      "attribute": "geometric_tolerance_with_datum_reference.datum_system",
      "rule": null,
      "detail": "[1]: #701 is datum_reference_compartment, not an entity type of SELECT datum_system_or_reference"
    }
  ]
}
```

- `file_schema`: the first `FILE_SCHEMA` string of the header (null if the header has none or
  it cannot be read).
- `version`: 1, the version of this output's shape.
- `checked_against`: the edition whose table the instances were checked against (below).
- `note`: null, or, when the file names an edition with no table here, a sentence saying so:
  it is checked as edition 4, so a reported rule may not exist in its own edition.
- `violations`, ordered by instance: `id` is the `#N`; `entity` the instance's type, lower
  case (`(a b c)` for a complex instance); `kind` what is wrong (below, or `rule`);
  `attribute` the `entity.attribute` concerned, or null; `rule` the `entity.label` of a
  violated rule, or null; `detail` the explanation.
- `valid`: true when `violations` is empty.

Exit status: 0 when there are no violations; 1 when there are (the JSON is still printed on
stdout, and their count on stderr) or when the file cannot be read (the error on stderr,
nothing on stdout); 2 for wrong usage. `quiddity.validate` returns the same dict and raises
`QuiddityError` only when the file cannot be read.

## Schema editions

haecceity carries two AP242 MIM long-form tables (`haecceity::express`):

- **Edition 4** (ISO 10303-242:2025), `{ 1 0 10303 442 7 1 4 }`: 2407 entity types.
- **Edition 1** (2014), `{ 1 0 10303 442 1 1 4 }`: 1726 entity types.

A file whose `FILE_SCHEMA` names one of these two (schema name and object identifier) is
checked against that edition. Any other file is checked against edition 4: AP242 editions 2
and 3 (no long form table is carried for them), other object identifiers, and other
application protocols. An AP214 or AP203 file is therefore checked as if it were AP242
edition 4. For such a file `note` says so: a violation reported for it may cite a rule or an
entity type its own edition does not have.

## What is checked

Each DATA instance (the header is not checked), as `Edition::validate_document` does:

| `kind` | Checked |
| --- | --- |
| `undeclared` | the entity name is an entity type of the edition |
| `combination` | the set of types is instantiable: no ABSTRACT supertype alone, a combination of subtypes the SUPERTYPE expressions allow, no unrelated parts |
| `internal-mapping` | a complex instance that is exactly one entity's supertype closure must be written as a simple record |
| `part-order`, `missing-part` | complex parts in alphabetical order, not repeated, every supertype present |
| `attribute-count` | the number of attributes (of each part, for a complex instance) |
| `unset` | `$` only where the attribute is OPTIONAL (or the aggregate's elements are) |
| `derived` | `*` exactly where an inherited attribute is redeclared as derived |
| `value-type` | INTEGER, REAL, NUMBER, STRING, BOOLEAN, LOGICAL and BINARY values; a reference where an entity is required |
| `enumeration` | enumeration values |
| `bound` | aggregate sizes against literal bounds |
| `untyped`, `typed` | a SELECT of defined types written as a typed parameter, and the type one of its members |
| `reference` | a referenced instance is of the required entity type, or of a member of the required SELECT |
| `dangling` | a referenced instance exists |

A reference to an external instance the Part 21 reader records is accepted without a type
check.

Then the rules of `haecceity::express_rules` (`kind` `rule`), each transcribed by hand from
edition 4's long form and evaluated with edition 4's entity types. A file checked against
edition 1 is held only to the rules edition 1 itself declares on the same entity (by label: the
edition 1 table carries rule labels, not their text); every rule on an entity edition 1 lacks
is not evaluated for it. The INVERSE rule and the global rule below, which the tables do not
record, are evaluated when the edition declares their entities, as edition 1 does. For example,
edition 1 declares only WR1 on `item_identified_representation_usage`, so UR1 and UR2 are not
reported for an edition 1 file.
A WHERE rule is violated only when it evaluates to FALSE, so a comparison with an unset (`$`)
value never violates; a UNIQUE rule ignores instances whose compared values are indeterminate.

- `thread` WR1–WR16, `turned_knurl` WR1–WR12
- `default_tolerance_table` WR1–WR2, `default_tolerance_table_cell` WR1–WR5
- `datum` WR1–WR4 and UR1, `datum_feature` WR1–WR2, `datum_target` WR1–WR5 and UR1,
  `placed_datum_target_feature` WR1–WR3, `datum_system` WR1 and UR1
- the INVERSE `datum_reference_compartment.owner` (exactly one `datum_system` lists a
  compartment)
- `geometric_tolerance` WR1, WR3, WR5; `geometric_tolerance_with_datum_reference` WR1;
  `flatness_tolerance`, `straightness_tolerance`, `roundness_tolerance`,
  `cylindricity_tolerance` WR1; `geometric_tolerance_relationship` WR1–WR3
- `plus_minus_tolerance` UR1
- `item_identified_representation_usage` UR1, UR2 and WR1
- `surface_texture_representation` WR1–WR5, `general_property_association` WR1–WR2
- `mechanical_design_and_draughting_relationship` WR1–WR3
- `draughting_model` UR1 and WR2, `default_model_geometric_view` UR1 and WR1–WR3
- the global rule `restrict_representation_for_surface_condition` WR1

The functions these rules call (`default_tolerance_table_cell_wr2` to `_wr5`,
`valid_datum_target_parameters`) are transcribed with them.

## What is not checked

- Every other WHERE rule, of entities and of defined types (such as a measure's sign): edition
  4's table names about 3,000 WHERE and UNIQUE rule labels; only those listed above are
  evaluated.
- Every other UNIQUE rule and every other global RULE.
- EXPRESS FUNCTIONs and PROCEDUREs other than those above; derived attribute values.
- INVERSE attributes and their cardinalities, except `datum_reference_compartment.owner`.
- UNIQUE aggregate elements (no repeated element in a SET or a UNIQUE LIST).
- STRING and BINARY widths, and aggregate bounds written as expressions.
- The HEADER section, and application-level conventions (CAx-IF recommended practices,
  units, PMI semantics).
