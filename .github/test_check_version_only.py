"""A release bump (our versions plus documentation) is version-only; anything else is not."""
import os
from pathlib import Path
import subprocess
import unittest
from check_version_only import NotVersionOnly, check, classify, git, git_changes, own_crates, MANIFESTS

ROOT = Path(__file__).resolve().parent.parent
# "Release 0.7.0-rc.9": the rc.8 -> rc.9 bump of seven files.
RC9 = "2ba9d7609403a1e0876330325c3f00f15cad73cb"


def have_rc9():
    try:
        git("cat-file", "-e", f"{RC9}^1^{{commit}}", cwd=ROOT)
        return True
    except subprocess.CalledProcessError:
        pass
    # CI checkouts are shallow: fetch the release commit and its parent.
    try:
        git("fetch", "-q", "--depth=2", "origin", RC9, cwd=ROOT)
        return True
    except subprocess.CalledProcessError:
        return False


def text(value):
    return lambda: value


class VersionOnly(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not have_rc9():
            if os.environ.get("CI"):
                raise RuntimeError(f"cannot fetch {RC9}")
            raise unittest.SkipTest(f"{RC9} not available offline")
        cls.crates = own_crates(git("show", f"{RC9}:{m}", cwd=ROOT).decode() for m in MANIFESTS)

    def show(self, rev, path):
        return git("show", f"{rev}:{path}", cwd=ROOT).decode()

    def changes(self, edit=None, extra=()):
        """The rc.9 bump's changes, with one file's new text edited, plus extra changes."""
        out = []
        for status, a, b, path, old, new in git_changes(f"{RC9}^1", RC9, cwd=ROOT):
            if edit and path == edit[0]:
                new = text(edit[1](new()))
            out.append((status, a, b, path, old, new))
        return out + list(extra)

    def modified(self, path, change):
        old = self.show(f"{RC9}^1", path)
        return ("M", "100644", "100644", path, text(old), text(change(old)))

    def classify(self, changes):
        return classify(changes, self.crates)

    def test_the_rc9_release_commit_is_version_only(self):
        self.assertEqual(self.crates, {"quiddity", "haecceity", "quiddity-py"})
        self.assertEqual(check(f"{RC9}^1", RC9, cwd=ROOT), ("0.7.0-rc.8", "0.7.0-rc.9"))

    def test_a_synthetic_changelog_heading_is_version_only(self):
        heading = lambda t: t.replace("## Unreleased", "## 0.7.0-rc.9 (2026-12-01)\n\nSame as rc.8.\n\n## Unreleased", 1)
        changes = [c for c in self.changes() if c[3] != "CHANGELOG.md"] + [self.modified("CHANGELOG.md", heading)]
        self.assertEqual(self.classify(changes), ("0.7.0-rc.8", "0.7.0-rc.9"))

    def docs_edits(self):
        rewrite = lambda t: "# Changelog\n\n## 0.7.0-rc.9 (2026-12-01)\n\n### Added\n\n- Everything.\n" + t[len(t) // 2:]
        return [
            self.modified("CHANGELOG.md", rewrite),
            self.modified("README.md", lambda t: t + "\nMore words.\n"),
            ("A", "000000", "100644", "docs/release-notes.md", text(""), text("# Notes\n")),
        ]

    def test_a_changelog_rewrite_and_docs_edits_are_version_only(self):
        changes = [c for c in self.changes() if c[3] != "CHANGELOG.md"] + self.docs_edits()
        self.assertEqual(self.classify(changes), ("0.7.0-rc.8", "0.7.0-rc.9"))

    def test_the_same_with_one_rust_line_is_not(self):
        changes = [c for c in self.changes() if c[3] != "CHANGELOG.md"] + self.docs_edits()
        changes.append(self.modified("src/lib.rs", lambda t: t + "// one more line\n"))
        with self.assertRaisesRegex(NotVersionOnly, "src/lib.rs"):
            self.classify(changes)

    def test_a_third_party_lock_version_is_not(self):
        bump = lambda t: t.replace('name = "serde"\nversion = "', 'name = "serde"\nversion = "9', 1)
        self.assertNotEqual(bump(self.show(RC9, "Cargo.lock")), self.show(RC9, "Cargo.lock"))
        with self.assertRaisesRegex(NotVersionOnly, "Cargo.lock"):
            self.classify(self.changes(edit=("Cargo.lock", bump)))

    def test_a_dependency_version_in_a_manifest_is_not(self):
        bump = lambda t: t.replace('pyo3 = { version = "0.30.1"', 'pyo3 = { version = "0.30.2"', 1)
        with self.assertRaises(NotVersionOnly):
            self.classify(self.changes(edit=("crates/quiddity-py/Cargo.toml", bump)))

    def test_a_pin_with_another_change_is_not(self):
        bump = lambda t: t.replace('features = ["cli", "json-import"]', 'features = ["cli"]', 1)
        with self.assertRaises(NotVersionOnly):
            self.classify(self.changes(edit=("crates/quiddity-py/Cargo.toml", bump)))

    def test_two_transitions_are_not(self):
        bump = lambda t: t.replace('__version__ == "0.7.0-rc.9"', '__version__ == "0.7.0"', 1)
        with self.assertRaisesRegex(NotVersionOnly, "one version transition"):
            self.classify(self.changes(edit=("tests/python/test_package.py", bump)))

    def test_an_added_line_in_a_version_file_is_not(self):
        with self.assertRaisesRegex(NotVersionOnly, "added or removed"):
            self.classify(self.changes(edit=("Cargo.toml", lambda t: t + "\n")))

    def test_docs_alone_are_not(self):
        with self.assertRaisesRegex(NotVersionOnly, "one version transition"):
            self.classify(self.docs_edits())


if __name__ == "__main__":
    unittest.main()
