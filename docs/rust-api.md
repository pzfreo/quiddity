# Rust API evolution

Before 1.0, a breaking Rust API change requires a minor release. The next release
is **0.5.0**: adding `#[non_exhaustive]` itself breaks struct literals, exhaustive
struct patterns and exhaustive enum matches. Versions are updated by the release
process. Patch releases preserve source compatibility, including default features.

## Extensible types

The following public records, documents, reports, errors and defaultable options
are non-exhaustive. Read their public fields normally, destructure with `..`, and
include a fallback in matches on extensible enums. New fields must preserve the
existing constructors; new enum variants must preserve existing variant shapes.
Renaming/removing fields or variants and changing field types still requires a
minor release. A non-exhaustive annotation is not a general semver exemption.

- `haecceity::anchor`: `AnchorRefusal`, `FaceAnchor`.
- `haecceity::brep_write`: `WriteOptions`, `PmiCarried`, `PmiRefusal`, `WriteError`, `WriteReport`.
- `haecceity::express`: `Violation`.
- `haecceity::express_rules`: `RuleViolation`.
- `haecceity::gvp`: `ValidationProperty`.
- `haecceity::mass`: `IntegrationBudget`, `SolidInertia`.
- `haecceity::json::presentation`: `Graphic`, `Presentation`, `TextPlacement`, `PolylineRole`.
- `haecceity::presentation`: `Callout`.
- `haecceity::mesh`: `FaceMesh`, `MeshRefusal`.
- `haecceity::overlap`: `OverlapRefusal`.
- `haecceity::p21`: `P21Error`.
- `haecceity::pmi`: `Accounting`, `CalloutLink`, `Finding`, `FindingKind`, `GraphicalCallout`, `Identifiers`, `PartIdentifiers`, `PartProvenance`, `PmiRead`, `Provenance`, `ReadError`, `SavedView`.
- `haecceity::pmi::verify`: `Problem`, `Snapshot`, `Verification`.
- `haecceity::pmi::write`: `EditionRewrite`, `GeometryCarrierExemption`, `LongStringWarning`, `Refusal`, `UpgradeRepair`, `UpgradeRepairKind`, `WriteError`, `WriteReport`.
- `haecceity::removal`: `Blocker`, `Emptied`, `RemovalPlan`, `RemovalRefusal`, `RemovalReport`.
- `haecceity::step`: `Assembly`, `Component`, `PartDefinition`, `PartPlacement`, `StepError`, `StepFile`.
- `haecceity::step::manifest`: `Common`, `Instance`, `Manifest`, `Product`, `Ranges`, `ReaderVersion`, `Refusal`, `ScanOptions`, `Source`, `Unowned`.
- `quiddity::correspondence`: `Change`, `Entry`, `FaceFingerprint`, `FeatureFingerprint`, `Recognition`, `RecognitionOptions`, `RecognitionWithEvidence`, `Thresholds`.
- `quiddity::evidence_view`: `EvidenceCandidate`, `EvidenceDocument`, `EvidenceFeature`, `EvidenceRecord`.
- `quiddity::features::angled_steps`: `AngledStep`.
- `quiddity::features::annular_grooves`: `AnnularGroove`.
- `quiddity::features::bevel`: `BevelReject`.
- `quiddity::features::blends`: `Blend`, `BlendPath`, `CircularBlendPath`, `StraightBlendPath`.
- `quiddity::features::bosses`: `BossRecord`.
- `quiddity::features::chamfers`: `Chamfer`, `ChamferOptions`.
- `quiddity::features::circular_blind_steps`: `CircularBlindStep`.
- `quiddity::features::circular_face_patterns`: `CircularFacePattern`.
- `quiddity::features::countersinks`: `CounterSink`.
- `quiddity::features::cylindrical_end_surface`: `CylindricalEndSurface`.
- `quiddity::features::cylindrical_profiles`: `CylindricalProfile`.
- `quiddity::features::discovery`: `DiscoveryRefusal`.
- `quiddity::features::edge_open_circular`: `EdgeOpenCircularPocket`, `OpenCircularSection`, `OpenCircularSectionSegment`.
- `quiddity::features::edge_open_prismatic`: `EdgeOpenPrismaticRecess`, `OpenPolygonalSection`, `OpenSectionOpening`.
- `quiddity::features::effective_surfaces`: `MaterialSideRefusalReason`, `OrientedRefusal`, `SurfaceRefusalReason`.
- `quiddity::features::evidence`: `EvidenceError`, `EvidenceStatus`, `Occurrence`, `RunMode`.
- `quiddity::features::face_grooves`: `FaceGroove`.
- `quiddity::features::fillets`: `Fillet`, `FilletOptions`.
- `quiddity::features::round_grooves`: `RoundGroove`, `RoundGrooveHost`.
- `quiddity::features::flats`: `Flat`.
- `quiddity::features::freeform_surfaces`: `BSplineSurfaceSupport`, `FreeformSurface`, `SurfaceContinuityLink`.
- `quiddity::features::grooves`: `Groove`.
- `quiddity::features::gussets`: `GussetRib`, `GussetRibPattern`.
- `quiddity::features::helical_springs`: `HelicalSpring`.
- `quiddity::features::hole_patterns`: `HolePattern`.
- `quiddity::features::holes`: `CounterBore`, `ExitObstruction`, `HoleOptions`, `HoleRecord`, `MouthChamfer`.
- `quiddity::features::interior_voids`: `InteriorVoid`, `InteriorVoidRefusal`.
- `quiddity::features::internal_bevels`: `InternalBevel`.
- `quiddity::features::levels`: `FaceLevel`, `FaceLevelOptions` (with `drafted_levels_max_deg` for drafted faces, each a `LevelDraft`), `RiserEvidence`, `RiserOptions`, and the functions `face_levels_with_faces`, `risers_with_faces` (`RiserWithFaces`).
- `quiddity::features::local_steps`: `LocalStep`, `LocalStepEnd`.
- `quiddity::features`: `FamilyFailure`, `Features`, `Inventory`.
- `quiddity::features::modelled_threads`: `ModelledThread`, `ModelledThreadRefusal`, `ThreadAxis`.
- `quiddity::features::oblique_through_steps`: `ObliqueThroughStep`.
- `quiddity::features::oriented_chamfers`: `OrientedChamfer`, `OrientedChamferOptions`.
- `quiddity::features::oriented_slots`: `OrientedSlot`, `OrientedSlotPattern`.
- `quiddity::features::outer_profile`: `OuterProfileRefusalReason`, `PlanarOuterProfile`, `ProfileArc`, `ProfileLine`, `ProfileSupport`.
- `quiddity::features::pads`: `PadError`, `PadOptions`, `RaisedPad`.
- `quiddity::features::paired_ramp_steps`: `PairedRampStep`.
- `quiddity::features::passages`: `Passage`, `PassageEnds`, `PassageFrame`, `PassageSection`, `PassageSectionVertex`, `SectionPassage`.
- `quiddity::features::plates`: `Plate`, `PlateOptions`.
- `quiddity::features::polygonal_bosses`: `PolygonalOptions`, `PolygonalPrism`.
- `quiddity::features::polygonal_oblique_through_steps`: `PolygonalObliqueThroughStep`.
- `quiddity::features::prismatic_pockets`: `PrismaticPocket`.
- `quiddity::features::prismatic_through_cuts`: `PrismaticThroughCut`.
- `quiddity::features::profiled_bores`: `DoubleDBore`, `DoubleDBoreOptions`.
- `quiddity::features::recess_patterns`: `PocketPattern`, `SlotPattern`.
- `quiddity::features::recess_records`: `Channel`, `FloorFillet`, `Pocket`, `Slot`.
- `quiddity::features::reconcile`: `Candidate`, `Disposition`, `Family`, `ReasonCode`.
- `quiddity::features::rectangular_blind_slots`: `RectangularBlindSlot`.
- `quiddity::features::repeating_profiles`: `RepeatingRadialProfile`, `RepeatingRadialProfileOptions`.
- `quiddity::features::round_bottom_slots`: `RoundBottomBlindSlot`.
- `quiddity::features::section_recess`: `ClosedSectionProfile`, `EndSurface`, `OpenSectionProfile`, `PlanarEndSurface`, `PlanarEndTerm`, `PlanarEnvelopeEndSurface`, `SectionEnd`, `SectionProfile`, `SectionRecess`, `SectionRecessArray`, `SectionRecessBodyRef`, `SectionRecessClassification`, `SectionRecessDocument`, `SectionRecessEnds`, `SectionRecessEvidence`, `SectionRecessFaceRef`, `SectionRecessGeometry`, `SectionRecessGrid`, `SectionRecessPattern`, `SectionRecessRefusal`.
- `quiddity::features::section_recess_family`: `SectionRecessProjection`.
- `quiddity::features::sections`: `LocalFrame`, `OccurrenceGeometry`, `SectionEnds`, `SectionValue`, `VertexValue`.
- `quiddity::features::semicircular_blind_slots`: `SemicircularBlindSlot`.
- `quiddity::features::sheet_metal`: `FlatOverlapWitness`, `FlatPatternPlan`, `FormedSheetFeature`, `SheetBend`, `SheetBendRelief`, `SheetEdgeTreatment`, `SheetFlange`, `SheetFlangeBounds`, `SheetMetalBody`, `SheetMetalOptions`, `UnfoldedBendStrip`, `UnfoldedFlangeFace`.
- `quiddity::features::thin_walls`: `ShellHistoryHint`, `ThinWallBody`, `UnpairedWallFace`, `WallFacePair`.
- `quiddity::features::through_notches`: `RectangularThroughNotch`.
- `quiddity::features::through_steps`: `ThroughStep`.
- `quiddity::features::turned`: `TurnedProfileKey`.
- `quiddity::features::turned_bodies`: `Bore`, `ProfileSegment`, `TurnedBody`.
- `quiddity::features::turned_profile_records`: `Taper`, `VGroove`.
- `quiddity::features::turned_steps`: `TurnedStep`.
- `quiddity::features::v_channels`: `VChannel`.
- `quiddity::frames`: `FrameRefusal`, `FramedError`, `FramedRecognition`, `PartFrame`.
- `quiddity::published_records`: `PublishedFeatures`.
- `quiddity::recognition`: `Bodies`, `BodyReason`, `Budget`, `ContinuityGroup`, `FaceAccounting`, `FaceRefusal`, `RecognitionDocument`, `Record`.
- `quiddity::serve`: `Failure`, `RecognitionOutput`.

Types re-exported at the crate root retain those names too: for example,
`quiddity::Fingerprints` is `quiddity::correspondence::Fingerprints`.

### Solid inertia

`Part::solid_inertia(solid)` measures the zero-based solid at uniform density 1
and caches its `SolidInertia`. The result gives signed `volume` (mm³), the
`centroid` (mm) and a symmetric row-major `tensor` (mm⁵). The tensor is
∭ (|d|² I − d dᵀ) dV, where d is the offset from the centroid. The diagonal
gives the moments about axes through the centroid and the off-diagonal entries
are negated products of inertia. The axes follow the part's coordinates.

```rust
if let Some(inertia) = part.solid_inertia(0) {
    let centroidal = inertia.tensor;
    let about_origin = inertia.about([0.0; 3]);
}
```

The parallel-axis shift uses the result's signed volume. Void shells subtract,
and reversing every face negates the volume and tensor while preserving the
centroid. The boundary choice follows `Part::solid_mass`. Volume and centroid
use the same flux convention as `Part::volume_centroid`, including its centroid
reference for shells with small gaps. For such shells the volume can differ
from the vertex-reference volume returned by `Part::solid_mass`. A missing
solid, zero volume, or a refused integral returns `None`. A shallow spherical
patch uses the same local chart for inertia and the solid centroid. If the
radius exceeds 1,024 times the diameter of a disk with the same patch area,
or the chart fails its projection, area or integration checks, inertia returns
`None` and `Part::volume_centroid` uses the legacy, less accurate integration.

Allow `1e-7` relative Frobenius error for accepted domes. A Ø10 mm × 0.1 mm
cylinder with an R=10,100 mm roof measured `3.85e-8`. At Z=10⁷ mm, one dome
was accepted upright and refused when tilted. The remote assembly check
uses the overall length. Two 200 mm cylinders of radius 0.0048828125 mm at
an offset of 5×10⁷ mm measured `4.08e-9`. When `SolidInertia::about` exceeds
the `f64` range, its non-finite entries appear as `null` in JSON. This can
happen at shifts of order 10¹⁵² mm, depending on volume.

## Construction and migration

Use the reader/recogniser for output-only records. For authored values, use:

- `Record::new(id, family, record_type, faces, parameters)`: starts unproved.
- `RecognitionOutput::new(recognition, document)` for an owned service result.
- `Fingerprints::new(scale)`: current fingerprint version, empty features/faces.
- `Occurrence::new(record, defining, context)` for caller-supplied evidence.
- `FamilyFailure::panicked(family, stage, message)` for a reported panic.
- `Finding::new(kind, part, ids, entity, detail)` for a diagnostic.
- `GraphicalCallout::new(id, name, links)` and
  `CalloutLink::new(association, definition, targets, entity)` for callout evidence.
- `Snapshot::new(doc, defs, read)` for PMI verification inputs.
- `WriteOptions::new(name).with_pmi(pmi)` for B-rep writes.
- `Assembly::new(product_definition, name, components)` and
  `Component::new(occurrence, definition)` for assembly descriptions.
- `EditionRewrite::new(id, from, to)`, `Blocker::new(id, entity, family, references)`
  and `Emptied::new(id, entity, attribute, lower)` for expected report values.
- Manifest `Refusal::new(products, entity, reason)` for an explicit refusal.
- `ScanOptions::default()` also offers `with_chunk_size`, `with_index_dir`,
  `with_no_product_hashes` and `with_instance_limit` builders.
- `Graphic::new(source, name)` for an initially empty presentation graphic.
- `TextPlacement::new(origin, x_axis, normal)` for a caller-supplied text frame;
  set optional public metadata afterward. `presentation::Callout::default()`
  creates empty annotation geometry.
- `Default::default()` followed by assignment for defaultable options and
  collections, including `Features`, `PublishedFeatures`, `Presentation`,
  `PartIdentifiers` and report types with defaults.

For example, an options literal becomes:

```rust
let mut options = quiddity::HoleOptions::default();
options.with_countersinks = true;
```

### Sheet-metal K-factor

Use `RecognitionOptions::default()` and call the fallible `set_k_factor` method
before recognising a part.

```rust
let mut options = quiddity::RecognitionOptions::default();
options.set_k_factor(0.45)?;
let recognised = quiddity::recognise_with(&part, &options);
```

`k_factor()` reads the configured value, which defaults to 0.5.
`set_k_factor` returns `InvalidKFactor` for a non-finite value or one outside
(0, 1]. The same options are accepted by `evidence_with`,
`correspondence::recognise_with_evidence_options` and the option-taking
recognition entry points in `file_api` and `serve`. Each flat pattern
reports the value it used in `flat_pattern.k_factor`.

`fingerprints_with(&part, &options)` and the Rust `fingerprints_file_with`
functions also use the K-factor in `RecognitionOptions` for STEP geometry.
Rust's `correspond` compares supplied fingerprints. Prepare both revisions
at one K, since a change between `checked` and `overlap` changes the
`flat_pattern_status` fingerprint trait and can make the matched sheet
`adapted`. Where a development's validity changes, K can also change flange
adoption and the suppression of duplicate slots, pockets and pads.

An exhaustive error match should preserve its existing arms and add a meaningful
fallback (usually reporting the error's `Display` text). Applications that refuse
unknown evidence can return their normal refusal; tests that require a particular
closed set should fail explicitly on an unknown variant. `UpgradeRepairKind::code()`
provides its stable writer-report code without a cross-crate exhaustive match.

`TextPlacement`, `presentation::Callout`, `PolylineRole`, `EvidenceStatus` and
`FaceAccounting` have grown before and are extensible too. Unknown proof/accounting
variants must fail closed in consumers; only `EvidenceStatus::Verified` grants
verification. Rust extensibility does not loosen JSON schema validation.

## Deliberately closed values

The survey also covers haecceity's geometry and semantic PMI APIs and quiddity's
planning/input values. Fixed mathematical representations (`V3`, `Bounds`, `Frame`,
`Curve`, `Surface`, `Arc`, `Pcurve`, HLR `Exact`), topology construction values
(`Edge`, `Loop`, `Face`, `Solid`, `Source`), identifier/quantity wrappers, EXPRESS
syntax values, PMI model values and standard-defined enums remain constructible
and exhaustive. Their fields and variants are a source compatibility commitment:
adding one requires a minor release. This also covers correspondence `Class`, the
stored and compared values `Fingerprints`, `Correspondence` and `Alignment` (Specify
builds and persists them as plain values), and
coordinate representations (`RecordFrame`, `FrameGauge`, `FilletAxis`, `ProfileAxis`, `Grid`).
Input tolerances without defaults remain explicit closed values; no tolerance or
recognition policy changed in this migration. Opaque objects with private state
already require their existing factory functions.

Rust source compatibility is separate from JSON/STEP compatibility. These
annotations do not change serialized data or grant permission to change a wire
schema. Keep the existing schema and fingerprint version policies.

## Automated checks

`.github/check_semver.py` uses pinned cargo-semver-checks 0.51.0, the latest stable
crates.io version of each published crate, and the default/JSON API
configuration. The lint job separately compiles supported feature-off builds.
Every run checks patch compatibility. Only a non-empty Unreleased
`### Breaking (Rust API)` section with an explicit `Pending version: X.Y.Z`
(at least the next minor before 1.0) sanctions detected breaks; on the release PR, the
manifest version's own, not yet published, `## X.Y.Z` section does. Historical or
empty sections do not qualify; tool failures always fail. See CONTRIBUTING.
The `f3d` conversion dependency is
excluded from this check to keep its cost bounded; its API changes remain subject
to the same release rule. CI separately audits Cargo.lock with cargo-audit 0.22.2.
