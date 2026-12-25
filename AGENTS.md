# Guide for coding agents

quiddity recognises manufacturing features in STEP files. This page is the short version: where
things are, how to check a change, and what must stay true. The rules in full are in
[CONTRIBUTING.md](CONTRIBUTING.md) and [docs/development.md](docs/development.md); if this page
disagrees with them or with the code, they win, and this page needs fixing.

## Where things are

| Change | Look in |
|---|---|
| Recognise a feature family | `src/features/<family>.rs`; order, records and wiring in `src/features/mod.rs` |
| Which faces a feature claims, evidence | `src/evidence_view.rs`, `src/body.rs`, `src/features/reconcile.rs` |
| The recognition document (JSON) | `src/recognition.rs`, `docs/recognition-7.md` |
| Working frame, placement | `src/frames.rs`, `src/framed_records.rs`, `src/placement.rs` |
| Match two revisions | `src/correspondence/` |
| Dimension planner | `src/dimensioning/` |
| Command line, serve mode | `src/cli.rs`, `src/serve.rs` |
| Read STEP | `crates/haecceity/src/p21.rs`, `step.rs`, `step/`, `express.rs` |
| Volume, area, moments | `crates/haecceity/src/mass.rs`, `mass/` |
| Shared volumes, clearance probes | `crates/haecceity/src/volume.rs`, `volume/` |
| Spline surfaces and curves | `crates/haecceity/src/nurbs.rs`, `nurbs/` |
| Meshes; hidden-line drawings | `crates/haecceity/src/mesh.rs`, `mesh/`; `hlr.rs` |
| PMI read and write; its drawing | `crates/haecceity/src/pmi/`; `presentation/`, `json/` |
| Python package | `crates/quiddity-py/`, `docs/python.md` |

`quiddity` (`src/`) decides what a shape is. `haecceity` (`crates/haecceity`) measures it and knows
nothing about features. Put geometry in haecceity and feature rules in quiddity.

Tests: private engine tests are in `tests/internal/` (register new files in its `mod.rs`), public
ones in `tests/*.rs` and `crates/haecceity/tests/`. Many modules also have tests at the end of the
file. The scripts that made the fixtures are `tools/make_*.py`.

## Search, don't read whole files

Several files are too long to read in one go: `mass.rs`, `pmi/write.rs` and `CHANGELOG.md` are each
about 100,000 tokens, and `volume.rs`, `mesh.rs`, `pmi/read.rs` and `step.rs` are 50,000 or more.
Find the function with `grep -n "fn name"` and read around it. Never open
`express_table.rs`, `step/manifest/reader_table.rs` (both tables), `Cargo.lock`, or anything under
`tests/fixtures` in full. `docs/history/` is a record of old work, not a description of the code.

## Check a change

```sh
python3 tools/quick_test.py                # every test but the slow ones, on an incremental build
python3 tools/quick_test.py --affected     # also the slow tests for the Rust files you changed
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

- Use the first command while editing (about 3 minutes, plus the build) and the rest before you
  push. It needs `cargo-nextest`.
- `--affected` finds slow tests by module, so it misses tests elsewhere that use your code. After
  a change to shared code, let CI's full run decide.
- To run one test: `python3 tools/quick_test.py -- name_of_test`.
- Don't use a plain debug build for tests; the geometry is far too slow in it.
- Without `QUIDDITY_CORPUS`, tests that need the corpus skip that part and still pass. Say so when
  you report results. CI has the corpus, but a ready PR runs only the faster tests: ask for the
  `full-ci` label when a change could alter results across many parts.

## What must stay true

- **Same input, same output, to the last bit,** on every run and for any number of threads. An
  optimisation keeps the arithmetic in the same order, or shows its output is unchanged.
- **Placement doesn't matter.** Turning or moving a part, or starting an edge loop at another edge,
  must not change what is found. Give a new recogniser a test for it.
- **Refuse rather than guess.** When something can't be proved, report the refusal. Don't drop it
  silently or return a likely value.
- **Never loosen a test, a tolerance or a floor to get a pass.** Find out why it fails.
- **Snapshots change only on purpose.** Don't edit them by hand. Regenerate them with
  `snapshot-tool`, which needs the corpus, and explain the difference in the PR.
- **Library code doesn't panic.** A bad file gets a typed error. haecceity lints against `unwrap`,
  `expect` and `panic!`; an exception needs an `allow` that states why it can't happen.
- **Public Rust API breaks need a minor version** and an entry under `Breaking (Rust API)`. New
  public result types are `#[non_exhaustive]`.
- **No confidential parts.** Never add a customer's file, or geometry taken from one, to the repo,
  an issue or a PR. Make a small synthetic part that shows the same fault.

## Pull requests

- One subject per PR. Use the template, say what you ran, and say what you didn't.
- For a bug fix, add a test that fails without the fix.
- A change users can see gets an entry under `## Unreleased` in `CHANGELOG.md`: what changed for
  them, then the limits.
- Changing `Cargo.toml`, `tests/fixtures`, `tests/common` or the test configuration makes CI run
  the full Linux suite.
- Merging, tagging and publishing are the maintainer's.
