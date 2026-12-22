import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

from quick_test import MAX_SECONDS, skipped  # noqa: E402

TIMES = {
    "haecceity mass::tests::slow": 9.0,
    "haecceity mass::tests::fast": 0.1,
    "haecceity mesh::tests::slow": 2.0,
    "quiddity::serve slow": 5.0,
}


class QuickTest(unittest.TestCase):
    def test_only_recorded_slow_tests_are_left_out(self):
        self.assertEqual(skipped(TIMES, 1.0), {
            ("haecceity", "mass::tests::slow"),
            ("haecceity", "mesh::tests::slow"),
            ("quiddity::serve", "slow"),
        })

    def test_a_changed_file_brings_back_its_slow_tests(self):
        changed = ["crates/haecceity/src/mass.rs", "tests/serve.rs"]
        self.assertEqual(skipped(TIMES, 1.0, changed), {("haecceity", "mesh::tests::slow")})

    def test_most_recorded_tests_are_quick(self):
        times = json.loads((ROOT / ".config/test-times.json").read_text())["Linux"]
        self.assertLess(len(skipped(times, MAX_SECONDS)), len(times) / 3)


if __name__ == "__main__":
    unittest.main()
