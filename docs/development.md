# Developing quiddity-rust

How the test suite establishes correctness, how the regression snapshots are kept, and how
to run the full checks. For using the library, see [the README](../README.md).

## Expected results

Functional tests are the specification: each names a specific part (a fixture under
`tests/fixtures`, a named part under `tests/fixtures/parts`, or a corpus part) and asserts
specific results on it. The corpus (`tests/fixtures/corpus.json`) is checked by rules, not by
pinned values: placement invariance, determinism, consistency between the evidence views, and
no panics. A behaviour change updates the specific test, with the reason in the change.

Beside them there is one small change alarm, `tests/fixtures/rust-snapshot/corpus_summary.json.gz`
(`tests/internal/corpus.rs`): per corpus part and golden fixture, the face and body counts, the
record count of every published family (refusal families included), the unproved records, and
the faces each accounting group claims. The semantic PMI snapshot (`pmi`) and the small
`notes` snapshot remain beside it. Point classification, volume probes and support coverage
are checked on inputs the tests generate (`crates/haecceity/tests/{classify,probes,patches}.rs`).

No OpenCascade output is kept as a reference: NIST's published expected PMI is the only outside
one. A snapshot records behavior; it does not establish geometric correctness. Do not remove
output to improve metrics, loosen a tolerance, or regenerate expectations merely to make a
failure pass. Investigate against the functional tests and rules, then review an intentional
behavior change and its decompressed snapshot diff.

## Quick local tests

While editing, run the quick tests on an incremental build:

```sh
python3 tools/quick_test.py                 # leaves out tests recorded at over a second
python3 tools/quick_test.py --affected      # also the slow tests for the Rust files changed since origin/main
python3 tools/quick_test.py -- name_of_test # arguments after -- go to cargo nextest run
```

It needs `cargo-nextest`. It builds with the `fast` profile (`Cargo.toml`): the release
optimisation, compiled incrementally. The times come from `.config/test-times.json`, and a test
with no recorded time runs. This is for the edit loop; the full checks below, or CI, still decide
whether a change passes.

## Regression snapshots

Commit source and input changes before generating, so provenance identifies a reproducible
Rust commit. `provenance.json` records its full commit hash, input hashes, and every
compressed snapshot hash. The maintainer tags releases; this tool creates no tags.
CI's Linux shards record each snapshot they verify; one job then checks that every committed
snapshot has a producer (`.config/snapshot-tests.json`) and that provenance matches.
Regeneration requires an explicit write flag supplied by the tool and is forbidden in CI.

```sh
export QUIDDITY_CORPUS=/path/to/pinned/corpus
export CARGO_BUILD_JOBS=6 RUST_TEST_THREADS=6
cargo run -p snapshot-tool --release --
cargo run -p snapshot-tool --release -- --diff BASE_REF
cargo run -p snapshot-tool --release -- --check
cargo fmt --all --check
cargo clippy --workspace --all-targets --release -- -D warnings
QUIDDITY_CORPUS_REQUIRED=1 cargo test --workspace --release
```

`--diff` decompresses the expectations for review; use `--file corpus_summary.json.gz` to
narrow it. Commit regenerated gzip files and provenance in the same change. `--check`
regenerates into a temporary directory and requires byte-identical compressed output on HEAD.
CI runs `--check --coverage-only` on what the shards recorded, so orphaned snapshots fail.
Normal tests only read expectations. Compressed files have a fixed gzip timestamp.

## Independent references by family

**S** is the corpus summary's exact per-family record counts (`tests/internal/corpus.rs`).
**L** is the independent
MFInstSeg/MFCAD++ class mapping and MFInstSeg ratchet (`tests/internal/mfinstseg.rs`,
`tests/fixtures/mfinstseg_mapping.json`). Label mappings are coarse and do not validate every
subtype. The corpus motion suite (`tests/internal/invariance.rs`) additionally checks the recognition
and correspondence families it exercises; motion alone cannot detect a missing feature.
No new independent references are claimed for legacy value-only helpers.

| Family | Independent references |
|---|---|
| `angled_steps` | S; L |
| `blends` | S |
| `bosses` | S |
| `chamfers` | S; L; analytic rolled planes (`src/features/chamfers.rs`) |
| `channels` | S; L |
| `circular_blind_steps` | S; L; analytic supporting planes (`src/features/circular_blind_steps.rs`) |
| `circular_face_patterns` | S |
| `countersinks` | S |
| `double_d_bores` | S; analytic wall claims + motion (`tests/internal/evidence.rs`) |
| `edge_open_circular_pockets` | S; analytic floor/hole claims (`tests/internal/evidence.rs`) |
| `edge_open_prismatic_recesses` | S; analytic wall/floor claims (`tests/internal/evidence.rs`) |
| `fillets` | S; L; analytic rolled supports (`src/features/fillets.rs`) |
| `flats` | S |
| `freeform_surfaces` | S |
| `grooves` | S |
| `gusset_rib_patterns` | S |
| `gusset_ribs` | S; analytic cap/slant claims (`tests/internal/evidence.rs`) |
| `hole_patterns` | S |
| `fillet_chains` | Analytic tangent, crease, and radius controls plus corpus face coverage and spring-edge checks (`tests/fillet_chains.rs`, `src/features/fillet_chains.rs`) |
| `fillet_groups` | Radius and side counts and exact face partition on the scored corpus parts (`tests/fillet_chains.rs`) |
| `holes` | S; L; analytic counterbores + motion (`tests/internal/tie_breaks.rs`) |
| `interior_voids` | S; analytic bounded-air fixtures (`src/features/interior_voids.rs`) |
| `local_steps` | analytic dimensions, end-face evidence, negatives and motion (`tests/internal/local_steps.rs`); L |
| `modelled_threads` | S; analytic thread fixtures (`tests/internal/modelled_threads.rs`) |
| `oblique_through_steps` | S; L |
| `polygonal_oblique_through_steps` | S (generated polyhedron, skew negative, legacy quad); L (`_1002`) |
| `oriented_chamfers` | S |
| `oriented_slot_patterns` | S |
| `oriented_slots` | S; L |
| `pads` | S; analytic pad fixtures (`tests/internal/pads.rs`) |
| `paired_ramp_steps` | S; L |
| `plates` | S |
| `pocket_patterns` | S |
| `pockets` | S; L |
| `polygonal_bosses` | S |
| `polygonal_stock` | S |
| `prismatic_pockets` | S; L; analytic prism fixtures (`tests/internal/prismatic_pockets.rs`) |
| `prismatic_through_cuts` | analytic box-minus-polygon controls: interrupted 3/4/6-wall mouths, blind negatives, volume and generic rigid motion (`tests/internal/prismatic_through_cuts.rs`) |
| `rectangular_blind_slots` | S; L |
| `repeating_radial_profiles` | S |
| `risers` | S |
| `round_bottom_blind_slots` | S; L |
| `section_passages` | S; L |
| `section_recess_patterns` | S; member-face unions + motion (`tests/internal/section_recess_publication.rs`, `tests/internal/section_recess.rs`) |
| `section_recesses` | S; geometry publication and motion (`tests/internal/section_recess_publication.rs`, `tests/internal/section_recesses.rs`) |
| `sheet_metal_bodies` | S |
| `slot_patterns` | S |
| `slots` | S |
| `step_levels` | S |
| `thin_wall_bodies` | S |
| `through_steps` | S; L |
| `turned_steps` | S |
| face levels (legacy `recognise_face_levels`) | **snapshot only** |
| passages (legacy roster) | **snapshot only** |
| planar outer profiles | analytic directed supports, source-edge correspondence, motion (`tests/internal/outer_profiles.rs`) |
| effective surfaces | material orientation, dependency consistency, motion (`tests/internal/effective_surfaces.rs`) |
| sections / cylindrical / end-surface geometry | refusal unit tests; motion (`tests/internal/section_geometry.rs`, `tests/internal/section_recess_geometry.rs`, `tests/internal/section_recess_helpers.rs`); value-only helpers: **snapshot only** |
| face accounting | analytic stock/feature controls, motion (`src/body.rs`), complete golden/corpus partition (`tests/face_accounting.rs`), MFInstSeg stock/feature labels |
| frames | motion equivariance, inverse point transforms, caller/working-face identity (`tests/internal/frames.rs`) |
| correspondence | handwritten analytic revision intent (`tests/fixtures/revisions/expected.json`), motion (`tests/internal/correspondence.rs`, `tests/internal/invariance.rs`) |
| mass / face integrals | analytic surfaces, independently integrated faces, corpus motion (`crates/haecceity/tests/face_{areas,moments,integrals}.rs`) |
| volume probes / face patches | independent ray geometry; answers known by construction (`crates/haecceity/tests/probes.rs`, `crates/haecceity/tests/patches.rs`) |
| PMI read/write | NIST expectations, stated design intent, analytic writer fixtures, semantic round trips (`crates/haecceity/tests/pmi_{read,write,roundtrip}.rs`, `tests/pmi_cli.rs`) |

The remaining ledgers (motion exceptions, NIST PMI rows) live in `tests/fixtures/references/`.
The OpenCascade captures, their ledgers, the oracle ledger and the capture tools were removed
on 29 Nov 2026.

## Labelled accuracy

`examples/mfinstseg_score.rs` compiles the same private Rust engine as the library and
retains the original caller-space evaluation semantics and committed class mapping. No feature flag is required:

```sh
cargo run --release --example mfinstseg_score -- DATASET IDS.txt OUT.json 6
QUIDDITY_MFINSTSEG=/path/to/MFInstSeg cargo test --release --lib regression_tests::mfinstseg
```

MFInstSeg has `steps/` and `labels/`; for MFCAD++ pass its STEP directory and append
`--mfcadpp`. Only defining faces count. Identical face sets are deduplicated; instance
matching is one-to-one at IoU >= 0.5; empty denominators score zero. Incomplete instance
labels retain semantic metrics. Input failures remain misses. Dataset files stay external;
use `tools/update_mfinstseg_baseline.py` only for non-regressing improvements.

## Corpus

The 100-file corpus is pinned by path and SHA-256 in `tests/fixtures/corpus.json`. CI checks
out only those input files at its recorded input-repository revision; it does not run Python
recognition or capture steps. Export `QUIDDITY_CORPUS` locally. CI requires it; developer runs
without a corpus may skip corpus work. The full release suite must include it. Additional
NIST AP242 files can be checked by exporting `HAECCEITY_NIST_PMI` and
`HAECCEITY_NIST_PMI_REQUIRED=1`; committed NIST fixtures always run.

## Native and wasm32 parity

CI's `wasm-parity` job runs `tools/wasm_parity.sh` (locally the same: export `QUIDDITY_CORPUS`,
`rustup target add wasm32-wasip1`, and have `node`). It builds the `wasm_parity` example of
haecceity natively and for `wasm32-wasip1`, runs both (the wasm build under node's WASI) over
the parts in `tools/wasm_parity/parts.txt` (the committed NIST AP242 and Specify fixtures, the
twisted ribbon, and the five pinned-corpus parts with known differences), and compares:

- every face's `Part::mesh` and `Part::triangulate` topology exactly: triangles in order, point
  count, boundary labels, convergence, folded-triangle count, or the refusal;
- their points within 1e-9 mm;
- `json::presentation::generated` for the part's own PMI: the text exactly, its numbers within
  one micrometre rounding step (accepted up to 1.5e-6 mm).

Any difference not listed in the platform's known list fails the job, and so does a listed face
that no longer differs, so the list only shrinks deliberately. Native meshes themselves differ
between platforms in the last bits that decide a few ties (the same wasm build differs from
Linux x86_64 native on 165 faces and from macOS arm64 native on 175, not all the same ones),
so there is one list per platform: `tools/wasm_parity/known-linux-x86_64.txt` (CI's runner) and
`tools/wasm_parity/known-macos-arm64.txt`. Other platforms have none and the script says so. It guarantees nothing for
parts outside the list, for UV parameters or folded-triangle areas, or for
`wasm32-unknown-unknown`, the browsers' target, which the `wasm` job only builds. Outputs are
left in `target/wasm-parity/`.

## Releases

The maintainer tags a release and publishes it on GitHub; nobody else does, and no session
publishes to crates.io or PyPI itself. A published release is the approval for both registries:

- **PyPI:** `python.yml` builds, tests and publishes the wheels and sdist (see
  [Python](python.md)).
- **crates.io:** `crates.yml` checks out the tag, refuses unless the tag, `quiddity`'s version
  and `haecceity`'s version agree, then publishes `haecceity` and `quiddity` in that order
  (Cargo waits until `haecceity` is in the index). A pre-release is not published (a manual run
  can). A crate whose version is already on crates.io is skipped, so a rerun publishes only
  what is missing. It uses crates.io [trusted publishing](https://crates.io/docs/trusted-publishing):
  no token is stored, and the job, in the GitHub environment `crates-io`, mints a short-lived
  one. Each crate's crates.io settings (Settings → Trusted Publishing → GitHub) name owner
  `pzfreo`, repository `quiddity`, workflow `crates.yml` and environment `crates-io`.
- **Backfill:** a manual run of `crates.yml` with `tag` (e.g. `v0.4.8`) publishes an earlier
  release's crates from its tag. It needs the maintainer's word each time.

Pull requests that touch either crate run `cargo publish --dry-run --locked -p haecceity -p quiddity`,
so a packaging break shows before a release.

## Layout

- `src/`: recognition, frames, feature records, fingerprints, correspondence and CLI.
- `crates/haecceity/`: STEP/Part 21, geometry, validity, integrals, drawings and semantic PMI.
- `tests/`: automatically discovered public integration tests.
- `tests/internal/`: private geometry/reference and snapshot unit tests, registered in `mod.rs`.
- `tests/fixtures/parts/`: named parts the functional tests read (`passages/`, `frames/`).
- `tests/fixtures/references/`: motion exceptions, each with its verdict and reason.
- `tests/fixtures/rust-snapshot/`: Rust-owned expectations and provenance.
- `cargo run -p snapshot-tool --release --`: the single snapshot regeneration/check/review tool.

Kernel limitations and historical findings remain documented in the source and reference
ledgers. Approximate boundaries, malformed solids, unsupported surfaces and ambiguous
geometry can yield explicit refusals or unproved claims. A successful parse is not a guarantee
that every family is recognised. Refer to the trust contract before consuming such claims.

See [Notes on matching OpenCascade](opencascade.md) for reader healing and boundary rules.
