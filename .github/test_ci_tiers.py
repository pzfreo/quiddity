"""Regression checks for PR selection and the independently listed tier inventory."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from ci_tiers import (
    SNAPSHOT_MAP, check_snapshot_map, check_snapshot_tests, check_source_aliases, check_tiers,
    full_tier_reason, narrow_fixtures, select, touched_tests,
)


class CiTiersTest(unittest.TestCase):
    def test_selects_fast_unrecorded_and_touched_tests(self):
        fast = ("quiddity", "engine::frames::tests::fast")
        unrecorded = ("haecceity", "mass::tests::new_test")
        integration = ("quiddity::manifest", "a_long_test")
        internal = ("quiddity", "regression_tests::invariance::motion::slice_2")
        source = ("quiddity", "engine::body::tests::slow")
        alias = ("haecceity", "volume::witness_tests::slow")
        other = ("haecceity::manifest", "a_long_test")
        untouched = ("quiddity", "engine::body_extra::tests::slow")
        tests = {fast, unrecorded, integration, internal, source, alias, other, untouched}
        durations = {" ".join(test): 20 for test in tests - {unrecorded}}
        durations[" ".join(fast)] = 10
        durations[" ".join(untouched)] = 10.001
        touched = touched_tests(tests, [
            "tests/manifest.rs", "tests/internal/invariance.rs", "src/body.rs",
            "crates/haecceity/src/volume_witness_tests.rs",
        ])
        self.assertEqual(set(select(tests, durations, touched)), tests - {other, untouched})
        self.assertEqual(touched_tests(tests, ["tests/common/parallel.rs"]),
                         {integration, internal, other})
        self.assertEqual(touched_tests(tests, ["crates/haecceity/tests/common/mod.rs"]), {other})
        self.assertIsNotNone(full_tier_reason(["tests/fixtures/references/example.json"]))
        self.assertIsNotNone(full_tier_reason(["crates/haecceity/Cargo.lock"]))
        self.assertIsNone(full_tier_reason([".config/test-times.json"]))

        assembly = ("quiddity::assembly_layout", "layout_test")
        manifest_cli = ("quiddity::manifest_cli", "layout_test")
        mfinstseg = ("quiddity", "regression_tests::mfinstseg::scoring_test")
        examples = ["examples/support/assembly_layout.rs", "examples/support/mfinstseg.rs"]
        self.assertEqual(
            touched_tests(tests | {assembly, manifest_cli, mfinstseg}, examples),
            {assembly, integration, manifest_cli, mfinstseg},
        )

    def test_path_module_check_rejects_a_mismatched_selector_prefix(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "src/cli.rs"
            source.parent.mkdir()
            attr = '#[path = "bin/quiddity/pmi_interchange.rs"]\n'
            source.write_text(attr + "mod pmi_interchange;\n")
            check_source_aliases(root, ["src/cli.rs"])
            source.write_text(attr + "mod renamed;\n")
            with self.assertRaisesRegex(ValueError, r"src/cli\.rs:1: uncovered"):
                check_source_aliases(root, ["src/cli.rs"])

    def test_a_library_test_module_under_tests_selects_the_library(self):
        lib = ("haecceity", "step::manifest::wire::differential::agrees")
        helper = ("haecceity::manifest_oracle", "a_long_test")
        other = ("haecceity", "volume::tests::slow")
        differential = "crates/haecceity/tests/manifest_wire/differential.rs"
        self.assertEqual(touched_tests({lib, helper, other}, [differential]), {lib, helper})
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            owner = root / "crates/haecceity/src/step/manifest/wire.rs"
            owner.parent.mkdir(parents=True)
            attr = '#[path = "../../../tests/manifest_wire/differential.rs"]\n'
            owner.write_text(attr + "mod differential;\n")
            check_source_aliases(root, ["crates/haecceity/src/step/manifest/wire.rs"])
            owner.write_text(attr + "mod renamed;\n")
            with self.assertRaisesRegex(ValueError, r"wire\.rs:1: uncovered"):
                check_source_aliases(root, ["crates/haecceity/src/step/manifest/wire.rs"])

    def test_coverage_rejects_a_gap_in_either_inventory(self):
        fast = ("quiddity", "fast")
        slow = ("quiddity", "slow")
        full = {fast, slow}
        durations = {"quiddity slow": 11}
        self.assertEqual(check_tiers(full, full, {fast}, durations, set()), {slow})
        self.assertEqual(check_tiers(full, full, full, durations, {slow}), set())
        for main, pr in [({fast}, {fast}), (full, set()), (full, full)]:
            with self.subTest(main=main, pr=pr), self.assertRaises(ValueError):
                check_tiers(full, main, pr, durations, set())

    def test_mapped_snapshots_select_their_tests_and_provenance_only(self):
        frames = ("quiddity", "regression_tests::frames::rust_snapshot_frames")
        pmi = ("quiddity::pmi_snapshot", "rust_snapshot_pmi")
        provenance = ("quiddity::snapshot_provenance", "pins_every_file")
        other = ("quiddity", "regression_tests::frames::slow_motion")
        tests = {frames, pmi, provenance, other}
        snapshot_map = {"frames": [" ".join(frames)], "pmi": [" ".join(pmi)]}
        check_snapshot_tests(snapshot_map, tests)

        def selected(paths):
            rest, mapped = narrow_fixtures(paths, snapshot_map)
            self.assertIsNone(full_tier_reason(rest))
            return touched_tests(tests, rest) | mapped

        self.assertEqual(selected(["tests/fixtures/rust-snapshot/frames/nist/a.step.json.gz"]),
                         {frames, provenance})
        self.assertEqual(selected(["tests/fixtures/rust-snapshot/pmi.json.gz"]), {pmi, provenance})
        self.assertEqual(selected(["tests/fixtures/rust-snapshot/provenance.json"]), {provenance})
        # Documentation: only provenance hashes it, and only under tests/fixtures.
        self.assertEqual(selected(["tests/fixtures/gvp/README.md",
                                   "tests/fixtures/revisions/LICENSE-gramil"]), {provenance})
        self.assertEqual(selected(["crates/haecceity/tests/fixtures/README.md",
                                   "tools/as_compare/fixtures/notes.md"]), set())
        with self.assertRaisesRegex(ValueError, "not in the inventory"):
            check_snapshot_tests({"frames": ["quiddity renamed"]}, tests)

    def test_unmapped_fixtures_force_the_full_tier(self):
        snapshot_map = {"frames": ["quiddity regression_tests::frames::rust_snapshot_frames"]}
        for path in ["tests/fixtures/rust-snapshot/new_family/a.json.gz",
                     "tests/fixtures/rust-snapshot/notes.txt",
                     "tests/fixtures/flats.step", "tests/fixtures/README.json",
                     "crates/haecceity/tests/fixtures/xcaf/part.step",
                     "tools/as_compare/fixtures/as.jsonl"]:
            with self.subTest(path=path):
                rest, mapped = narrow_fixtures([path], snapshot_map)
                self.assertEqual(mapped, set())
                self.assertIsNotNone(full_tier_reason(rest))
        self.assertIsNotNone(full_tier_reason([SNAPSHOT_MAP]))

    def test_an_added_or_deleted_snapshot_forces_the_full_tier(self):
        # Only the full run's snapshot-coverage job notices an orphan or a missing snapshot.
        snapshot_map = {"frames": ["quiddity regression_tests::frames::rust_snapshot_frames"]}
        path = "tests/fixtures/rust-snapshot/frames/new.json.gz"
        rest, mapped = narrow_fixtures([path], snapshot_map, {path})
        self.assertEqual(mapped, set())
        self.assertIsNotNone(full_tier_reason(rest))
        rest, mapped = narrow_fixtures([path], snapshot_map, set())
        self.assertIsNone(full_tier_reason(rest))

    def test_snapshot_map_must_be_what_the_full_run_recorded(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ["frames/a/b.json.gz", "frames/c.json.gz", "pmi.json.gz"]:
                (root / "tests/fixtures/rust-snapshot" / name).parent.mkdir(parents=True,
                                                                           exist_ok=True)
                (root / "tests/fixtures/rust-snapshot" / name).write_bytes(b"")
            owners = root / "owners"

            def record(name, test):
                path = owners / name / test.replace(":", "+").replace(" ", "+")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(test + "\n")

            record("frames/a/b.json.gz", "quiddity f::slice_0")
            record("frames/c.json.gz", "quiddity f::slice_1")
            (root / ".config").mkdir()
            (root / SNAPSHOT_MAP).write_text("{}")
            with self.assertRaisesRegex(ValueError, r"no test recorded.*'pmi'"):
                check_snapshot_map(root, owners)
            record("pmi.json.gz", "quiddity::pmi_snapshot rust_snapshot_pmi")
            with self.assertRaisesRegex(ValueError, r"stale for \['frames', 'pmi'\]"):
                check_snapshot_map(root, owners)
            check_snapshot_map(root, owners, write=True)
            check_snapshot_map(root, owners)
            self.assertEqual(json.loads((root / SNAPSHOT_MAP).read_text()), {
                "frames": ["quiddity f::slice_0", "quiddity f::slice_1"],
                "pmi": ["quiddity::pmi_snapshot rust_snapshot_pmi"],
            })
            record("pmi.json.gz", "quiddity::pmi_snapshot moved_test")
            with self.assertRaisesRegex(ValueError, r"stale for \['pmi'\]"):
                check_snapshot_map(root, owners)
